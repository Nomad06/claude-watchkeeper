import AppKit
import SwiftUI
import XCTest
@testable import WatchkeeperCore

@MainActor
final class SnapshotTests: XCTestCase {
    private var goldensDir: URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("Goldens", isDirectory: true)
    }

    /// Every `m1`–`m5` state, from the designs' sample data (`DesignFixtures`), then `n1` and
    /// `n2` from theirs (`NotificationFixtures`).
    static func cases() throws -> [(name: String, view: AnyView)] {
        func panel(_ m: AppModel) -> AnyView {
            AnyView(PanelView(model: m, maxListHeight: 2000, animatePulse: false, scrollable: false))
        }
        let settingsFixture = try NotificationFixtures.makeSettingsFixture()
        let n2Cards = try NotificationFixtures.n2Cards()
        return [
            ("m1-icon", AnyView(StatusItemCatalogView())),
            ("m2-sessions", panel(DesignFixtures.m2Model())),
            ("m3a-detail", panel(DesignFixtures.m3aModel())),
            ("m3b-permission", panel(DesignFixtures.m3bModel())),
            ("m4-logbook", panel(DesignFixtures.m4Model())),
            ("m5-nothing-running", panel(DesignFixtures.m5NothingRunning())),
            ("m5-paused", panel(DesignFixtures.m5Paused())),
            ("m5-daily-limit", panel(DesignFixtures.m5DailyLimit())),
            ("m5-quiet", panel(DesignFixtures.m5Quiet())),
            ("m5-needs-fixing", panel(DesignFixtures.m5NeedsFixing())),
            ("m5-agent-down", panel(DesignFixtures.agentDown())),
            ("n1-settings", AnyView(SettingsView(settings: settingsFixture.settings, appModel: settingsFixture.appModel, scrollable: false))),
            ("n2-banners", AnyView(N2Board(cards: n2Cards))),
        ]
    }

    func testSnapshotsMatchGoldens() throws {
        let cases = try Self.cases()

        let update = ProcessInfo.processInfo.environment["UPDATE_GOLDENS"] == "1"
        try FileManager.default.createDirectory(at: goldensDir, withIntermediateDirectories: true)

        for (name, view) in cases {
            let pngData = try renderPNG(view: view)
            let goldenURL = goldensDir.appendingPathComponent("\(name).png")
            if update {
                try pngData.write(to: goldenURL)
                continue
            }
            guard FileManager.default.fileExists(atPath: goldenURL.path) else {
                XCTFail("Missing golden PNG \(goldenURL.path). Re-run with UPDATE_GOLDENS=1.")
                continue
            }
            let expectedData = try Data(contentsOf: goldenURL)
            if pngData == expectedData {
                continue
            }
            let diff = try compareImages(actual: pngData, expected: expectedData)
            if !diff.matches {
                let actualURL = goldensDir.appendingPathComponent("\(name).actual.png")
                try pngData.write(to: actualURL)
                XCTFail("\(name) drifted from golden: \(diff.reason). Wrote \(actualURL.path)")
            }
        }
    }

    private func renderPNG(view: AnyView) throws -> Data {
        let renderer = ImageRenderer(content: view.environment(\.watchkeeperIsSnapshot, true))
        renderer.scale = 2.0
        renderer.proposedSize = .unspecified
        guard let cgImage = renderer.cgImage else {
            throw NSError(domain: "SnapshotTests", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed to rasterize view"])
        }
        let srgb = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: cgImage.width,
            pixelsHigh: cgImage.height,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .calibratedRGB,
            bytesPerRow: cgImage.width * 4,
            bitsPerPixel: 32
        )
        guard let rep else {
            throw NSError(domain: "SnapshotTests", code: 2)
        }
        guard let ctx = CGContext(
            data: rep.bitmapData,
            width: cgImage.width,
            height: cgImage.height,
            bitsPerComponent: 8,
            bytesPerRow: rep.bytesPerRow,
            space: srgb,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            throw NSError(domain: "SnapshotTests", code: 3)
        }
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: cgImage.width, height: cgImage.height))
        guard let png = rep.representation(using: .png, properties: [:]) else {
            throw NSError(domain: "SnapshotTests", code: 4)
        }
        return png
    }

    private func compareImages(actual: Data, expected: Data) throws -> (matches: Bool, reason: String) {
        guard let aRep = NSBitmapImageRep(data: actual),
              let eRep = NSBitmapImageRep(data: expected) else {
            return (false, "unable to decode PNG data")
        }
        if aRep.pixelsWide != eRep.pixelsWide || aRep.pixelsHigh != eRep.pixelsHigh {
            return (false, "dimensions differ: actual \(aRep.pixelsWide)x\(aRep.pixelsHigh) vs expected \(eRep.pixelsWide)x\(eRep.pixelsHigh)")
        }
        let w = min(aRep.pixelsWide, eRep.pixelsWide)
        let h = min(aRep.pixelsHigh, eRep.pixelsHigh)
        guard let aPtr = aRep.bitmapData, let ePtr = eRep.bitmapData else {
            return (false, "missing bitmap data")
        }
        var totalDiff: Int = 0
        var differingPixels: Int = 0
        let pixelCount = max(1, w * h)
        for y in 0..<h {
            let aRow = aPtr + y * aRep.bytesPerRow
            let eRow = ePtr + y * eRep.bytesPerRow
            for x in 0..<w {
                let off = x * 4
                let dR = abs(Int(aRow[off]) - Int(eRow[off]))
                let dG = abs(Int(aRow[off + 1]) - Int(eRow[off + 1]))
                let dB = abs(Int(aRow[off + 2]) - Int(eRow[off + 2]))
                let dA = abs(Int(aRow[off + 3]) - Int(eRow[off + 3]))
                let maxCh = max(max(dR, dG), max(dB, dA))
                totalDiff += dR + dG + dB + dA
                if maxCh > 32 {
                    differingPixels += 1
                }
            }
        }
        let meanDiff = Double(totalDiff) / Double(pixelCount * 4)
        let mismatchFraction = Double(differingPixels) / Double(pixelCount)
        // Allows a few antialiased edge pixels, not one changed letter (about 250 pixels at
        // scale 2) or a changed color.
        if meanDiff <= 0.3 && mismatchFraction <= 0.0001 {
            return (true, "")
        }
        return (
            false,
            String(format: "meanDiff=%.3f differingPixels=%d (%.3f%%)", meanDiff, differingPixels, mismatchFraction * 100.0)
        )
    }
}
