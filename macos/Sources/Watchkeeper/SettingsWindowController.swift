import AppKit
import SwiftUI
import WatchkeeperCore

/// Manages the Watchkeeper Settings NSWindow (`n1`). Builds its SwiftUI hierarchy on open
/// and drops it on close so background RSS stays minimal.
@MainActor
final class SettingsWindowController: NSObject, NSWindowDelegate {
    private let settingsModel: SettingsModel
    private let appModel: AppModel
    private var window: NSWindow?

    init(settingsModel: SettingsModel, appModel: AppModel) {
        self.settingsModel = settingsModel
        self.appModel = appModel
        super.init()
    }

    func show() {
        let win = ensureWindow()
        let rootView = SettingsView(settings: settingsModel, appModel: appModel, scrollable: true)
        let hosting = NSHostingView(rootView: rootView)
        win.contentView = hosting
        win.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        Task {
            await settingsModel.loadAll()
        }
    }

    func windowWillClose(_ notification: Notification) {
        window?.contentView = nil
    }

    private func ensureWindow() -> NSWindow {
        if let window {
            return window
        }
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1040, height: 780),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        win.title = "Watchkeeper Settings"
        win.minSize = NSSize(width: 780, height: 600)
        win.appearance = NSAppearance(named: .darkAqua)
        win.backgroundColor = Tokens.Colors.popoverNS
        win.isReleasedWhenClosed = false
        win.center()
        win.delegate = self
        self.window = win
        return win
    }
}
