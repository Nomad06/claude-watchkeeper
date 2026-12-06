import AppKit
import SwiftUI
import WatchkeeperCore

private final class KeyHandlingPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// Manages the non-activating dark NSPanel anchored below the menu bar status item.
/// Builds the SwiftUI NSHostingView on open and releases it on close to keep idle RSS low.
@MainActor
final class PanelController: NSObject, NSWindowDelegate {
    private let model: AppModel
    private var panel: KeyHandlingPanel?
    private var globalClickMonitor: Any?
    private var localKeyMonitor: Any?
    var onVisibilityChanged: ((Bool) -> Void)?

    var isOpen: Bool {
        panel?.isVisible ?? false
    }

    init(model: AppModel) {
        self.model = model
        super.init()
    }

    func toggle(anchoredTo button: NSStatusBarButton?) {
        if isOpen {
            close()
        } else {
            open(anchoredTo: button)
        }
    }

    func open(anchoredTo button: NSStatusBarButton?) {
        let screen = button?.window?.screen ?? NSScreen.main ?? NSScreen.screens.first
        let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
        let maxPanelHeight = floor(visibleFrame.height * 0.80)
        let maxListHeight = max(240, maxPanelHeight - 140)

        let p = ensurePanel()
        let rootView = PanelView(model: model, maxListHeight: maxListHeight)
        let hosting = NSHostingView(rootView: rootView)
        hosting.translatesAutoresizingMaskIntoConstraints = true
        let fitting = hosting.fittingSize
        let width = Tokens.Sizes.popoverWidth
        let height = min(maxPanelHeight, max(220, fitting.height))

        hosting.frame = NSRect(x: 0, y: 0, width: width, height: height)
        p.contentView = hosting

        let origin = panelOrigin(size: NSSize(width: width, height: height), button: button, visibleFrame: visibleFrame)
        p.setFrame(NSRect(origin: origin, size: NSSize(width: width, height: height)), display: true)
        p.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: false)
        installMonitors()
        onVisibilityChanged?(true)
    }

    func close() {
        removeMonitors()
        guard let panel, panel.isVisible else {
            self.panel?.contentView = nil
            onVisibilityChanged?(false)
            return
        }
        panel.orderOut(nil)
        // Drop SwiftUI view hierarchy when closed so idle RSS stays low.
        panel.contentView = nil
        onVisibilityChanged?(false)
    }

    func windowDidResignKey(_ notification: Notification) {
        close()
    }

    private func ensurePanel() -> KeyHandlingPanel {
        if let panel {
            return panel
        }
        let p = KeyHandlingPanel(
            contentRect: NSRect(x: 0, y: 0, width: Tokens.Sizes.popoverWidth, height: 400),
            styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        p.level = .statusBar
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
        p.appearance = NSAppearance(named: .darkAqua)
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = true
        p.isMovable = false
        p.hidesOnDeactivate = false
        p.delegate = self
        self.panel = p
        return p
    }

    private func panelOrigin(size: NSSize, button: NSStatusBarButton?, visibleFrame: NSRect) -> NSPoint {
        let gap: CGFloat = 6
        if let button, let btnWindow = button.window {
            let btnRect = btnWindow.convertToScreen(button.convert(button.bounds, to: nil))
            var x = btnRect.maxX - size.width
            x = max(visibleFrame.minX + 8, min(x, visibleFrame.maxX - size.width - 8))
            var y = btnRect.minY - gap - size.height
            y = max(visibleFrame.minY + 8, min(y, visibleFrame.maxY - size.height - 4))
            return NSPoint(x: x, y: y)
        }
        let x = visibleFrame.maxX - size.width - 12
        let y = visibleFrame.maxY - size.height - 8
        return NSPoint(x: x, y: y)
    }

    private func installMonitors() {
        removeMonitors()
        globalClickMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.close()
            }
        }
        localKeyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, self.isOpen else { return event }
            if self.handleKeyDown(event) {
                return nil
            }
            return event
        }
    }

    private func removeMonitors() {
        if let globalClickMonitor {
            NSEvent.removeMonitor(globalClickMonitor)
            self.globalClickMonitor = nil
        }
        if let localKeyMonitor {
            NSEvent.removeMonitor(localKeyMonitor)
            self.localKeyMonitor = nil
        }
    }

    private func handleKeyDown(_ event: NSEvent) -> Bool {
        // Don't hijack typing when focused inside a text field (e.g. logbook search).
        let firstResponderIsText = (panel?.firstResponder as? NSTextView) != nil

        switch event.keyCode {
        case 53: // Escape
            if case .detail = model.route {
                model.switchTab(.sessions)
                return true
            }
            if model.route == .logbook && model.searchOpen {
                model.searchOpen = false
                model.searchQuery = ""
                model.searchResults = []
                return true
            }
            close()
            return true
        case 126 where !firstResponderIsText: // Up arrow
            model.moveSelection(delta: -1)
            return true
        case 125 where !firstResponderIsText: // Down arrow
            model.moveSelection(delta: 1)
            return true
        case 36 where !firstResponderIsText, 76 where !firstResponderIsText: // Return / Enter
            model.activateSelected()
            return true
        case 3 where event.modifierFlags.contains(.command): // Cmd+F
            if model.route == .logbook {
                model.searchOpen.toggle()
                return true
            }
            return false
        default:
            return false
        }
    }
}
