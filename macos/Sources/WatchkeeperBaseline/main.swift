import AppKit
import SwiftUI

// The M4 memory baseline (IMPLEMENTATION §4 M4, first step): the smallest status-item app, with
// no Watchkeeper code, to see what AppKit alone costs. With `--panel` it also opens one SwiftUI
// panel at launch and closes it after 4 seconds, to see what SwiftUI adds.
// `macos/measure-rss.sh` runs it; tests never do.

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
    private let withPanel: Bool
    private var item: NSStatusItem?
    private var panel: NSPanel?

    init(withPanel: Bool) {
        self.withPanel = withPanel
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.title = "WK"
        self.item = item
        guard withPanel else { return }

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
            self?.panel?.close()
            self?.panel = nil
        }
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let delegate = BaselineDelegate(withPanel: CommandLine.arguments.contains("--panel"))
    app.delegate = delegate
    withExtendedLifetime(delegate) {
        app.run()
    }
}
