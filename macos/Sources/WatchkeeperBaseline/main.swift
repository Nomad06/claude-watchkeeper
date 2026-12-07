import AppKit

// The M4 memory baseline, part 1 (IMPLEMENTATION §4 M4, first step): an empty status-item app.
// AppKit lifecycle and one NSStatusItem; no SwiftUI and no Watchkeeper code, so it shows what
// AppKit alone costs. WatchkeeperBaselinePanel is the same app with one SwiftUI panel.
// `macos/measure-rss.sh` runs both; tests never do.

@MainActor
final class BaselineDelegate: NSObject, NSApplicationDelegate {
    private var item: NSStatusItem?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.title = "WK"
        self.item = item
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
