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

    func testSnapshotsMatchGoldens() throws {
        let settingsFixture = try NotificationFixtures.makeSettingsFixture()
        let n2Cards = try NotificationFixtures.n2Cards()
        let cases: [(name: String, view: AnyView)] = [
            ("m1-icon", AnyView(StatusItemCatalogView(now: SnapshotFixtures.fixedNow))),
            ("m2-sessions", AnyView(PanelView(model: SnapshotFixtures.makeSessionsModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("m3a-detail", AnyView(PanelView(model: SnapshotFixtures.makeDetailModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("m3b-permission", AnyView(PanelView(model: SnapshotFixtures.makePermissionModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("m4-logbook", AnyView(PanelView(model: SnapshotFixtures.makeLogbookModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("m5-empty", AnyView(PanelView(model: SnapshotFixtures.makeEmptyModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("m5-problem", AnyView(PanelView(model: SnapshotFixtures.makeProblemModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("m5-paused", AnyView(PanelView(model: SnapshotFixtures.makePausedModel(), maxListHeight: 720, animatePulse: false, scrollable: false))),
            ("n1-settings", AnyView(SettingsView(settings: settingsFixture.settings, appModel: settingsFixture.appModel, scrollable: false))),
            ("n2-banners", AnyView(N2Board(cards: n2Cards))),
        ]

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
        if abs(aRep.pixelsWide - eRep.pixelsWide) > 4 || abs(aRep.pixelsHigh - eRep.pixelsHigh) > 8 {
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
                if maxCh > 16 {
                    differingPixels += 1
                }
            }
        }
        let meanDiff = Double(totalDiff) / Double(pixelCount * 4)
        let mismatchFraction = Double(differingPixels) / Double(pixelCount)
        if meanDiff <= 3.5 && mismatchFraction <= 0.025 {
            return (true, "")
        }
        return (
            false,
            String(format: "meanDiff=%.2f differingPixels=%.2f%%", meanDiff, mismatchFraction * 100.0)
        )
    }
}
