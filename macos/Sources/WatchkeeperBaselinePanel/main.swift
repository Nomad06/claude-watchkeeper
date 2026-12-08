import AppKit
import SwiftUI

// The M4 memory baseline, part 2: the empty status-item app of WatchkeeperBaseline, plus one
// SwiftUI panel. The panel opens at launch and closes after 4 seconds, so RSS can be read with
// it open and after it closed. No Watchkeeper code. `macos/measure-rss.sh` runs it.

struct BaselinePanel: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Baseline").font(.headline)
            ForEach(0..<8, id: \.self) { i in
                HStack {
                    Circle().frame(width: 8, height: 8)
                    Text("Row \(i)")
                    Spacer()
                    Button("Open") {}
                }
            }
        }
        .padding(14)
        .frame(width: 380)
    }
}

@MainActor
final class BaselineDelegate: NSObject, NSApplicationDelegate {
    private var item: NSStatusItem?
    private var panel: NSPanel?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.title = "WK"
        self.item = item

        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 380, height: 320),
            styleMask: [.nonactivatingPanel, .titled],
            backing: .buffered,
            defer: false
        )
        panel.isReleasedWhenClosed = false
        panel.contentView = NSHostingView(rootView: BaselinePanel())
        panel.center()
        panel.orderFrontRegardless()
        self.panel = panel
        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            // Closed the way Watchkeeper.app closes its panel: hidden, the SwiftUI view dropped.
            self?.panel?.orderOut(nil)
            self?.panel?.contentView = nil
            self?.panel = nil
        }
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let delegate = BaselineDelegate()
    app.delegate = delegate
    withExtendedLifetime(delegate) {
        app.run()
    }
}
