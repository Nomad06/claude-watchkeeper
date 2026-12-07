import AppKit
import Darwin
import SwiftUI
import XCTest
@testable import WatchkeeperCore

/// A regression guard for the panel's own cost inside the test process. It is not the app's
/// memory budget (closed ≤ 30 MB, open ≤ 60 MB): `macos/measure-rss.sh` measures that on the
/// bundled app, run by the maintainer on a Mac with a menu bar.
@MainActor
final class MemoryBaselineTests: XCTestCase {
    private func processMemoryBytes() -> (resident: UInt64, footprint: UInt64) {
        var basic = mach_task_basic_info()
        var basicCount = mach_msg_type_number_t(MemoryLayout<mach_task_basic_info>.size / MemoryLayout<integer_t>.size)
        let kerr1 = withUnsafeMutablePointer(to: &basic) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(basicCount)) {
                task_info(mach_task_self_, task_flavor_t(MACH_TASK_BASIC_INFO), $0, &basicCount)
            }
        }

        var vmInfo = task_vm_info_data_t()
        var vmCount = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let kerr2 = withUnsafeMutablePointer(to: &vmInfo) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(vmCount)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &vmCount)
            }
        }

        let res = (kerr1 == KERN_SUCCESS) ? basic.resident_size : 0
        let fp = (kerr2 == KERN_SUCCESS) ? vmInfo.phys_footprint : res
        return (res, fp)
    }

    /// I2 (round 1): plan §4 M4 wants an empty status-item app with no SwiftUI, then the same
    /// app with one SwiftUI panel. The two baseline targets must stay that way.
    func testBaselineTargetsSplitAppKitFromSwiftUI() throws {
        let macos = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let base = try String(contentsOf: macos.appendingPathComponent("Sources/WatchkeeperBaseline/main.swift"), encoding: .utf8)
        XCTAssertFalse(base.contains("import SwiftUI"), "the baseline is AppKit only")
        XCTAssertTrue(base.contains("NSStatusItem"))
        let panel = try String(contentsOf: macos.appendingPathComponent("Sources/WatchkeeperBaselinePanel/main.swift"), encoding: .utf8)
        XCTAssertTrue(panel.contains("import SwiftUI") && panel.contains("NSHostingView"), "the panel variant adds one SwiftUI panel")
    }

    func testPanelOpenAndClosedMemoryDelta() {
        let before = processMemoryBytes()

        var hosting: NSHostingView<PanelView>? = NSHostingView(
            rootView: PanelView(model: DesignFixtures.m2Model(), maxListHeight: 600, animatePulse: false)
        )
        hosting?.frame = NSRect(x: 0, y: 0, width: Tokens.Sizes.popoverWidth, height: 600)
        hosting?.layoutSubtreeIfNeeded()
        _ = hosting?.fittingSize

        let whileOpen = processMemoryBytes()
        hosting = nil
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        let afterClose = processMemoryBytes()

        let mb: (UInt64) -> Double = { Double($0) / (1024.0 * 1024.0) }
        let openDeltaMB = mb(whileOpen.footprint > before.footprint ? whileOpen.footprint - before.footprint : 0)
        print(
            String(
                format: "Panel cost inside xctest (not the app budget): before_res=%.1fMB open_res=%.1fMB after_res=%.1fMB | before_fp=%.1fMB open_fp=%.1fMB after_fp=%.1fMB open_delta=%.1fMB",
                mb(before.resident), mb(whileOpen.resident), mb(afterClose.resident),
                mb(before.footprint), mb(whileOpen.footprint), mb(afterClose.footprint),
                openDeltaMB
            )
        )
        XCTAssertLessThan(openDeltaMB, 45.0, "Building the panel's views grew the test process by more than 45 MB")
    }
}
