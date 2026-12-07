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
    private var hosting: FittingHostingView<PanelView>?
    private var maxPanelHeight: CGFloat = 600
    private var refitPending = false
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
        // Native plan Part A item 6: at most 80 % of the screen; the list scrolls, the header
        // and footer stay.
        maxPanelHeight = floor(visibleFrame.height * 0.80)
        let maxListHeight = max(160, maxPanelHeight - 220)

        let p = ensurePanel()
        ControlFocus.shared.reset()
        let hosting = FittingHostingView(rootView: PanelView(model: model, maxListHeight: maxListHeight))
        hosting.onSizeChange = { [weak self] in self?.scheduleRefit() }
        p.contentView = hosting
        self.hosting = hosting

        let size = fittingSize()
        let origin = panelOrigin(size: size, button: button, visibleFrame: visibleFrame)
        p.setFrame(NSRect(origin: origin, size: size), display: true)
        p.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: false)
        installMonitors()
        onVisibilityChanged?(true)
    }

    private func fittingSize() -> NSSize {
        let fit = hosting?.fittingSize ?? .zero
        return NSSize(width: Tokens.Sizes.popoverWidth, height: min(maxPanelHeight, max(120, ceil(fit.height))))
    }

    /// The content changed height (another route, a new card): keep the top edge under the
    /// menu bar and grow or shrink downwards.
    private func scheduleRefit() {
        guard !refitPending else { return }
        refitPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.refitPending = false
            guard let panel = self.panel, panel.isVisible else { return }
            let size = self.fittingSize()
            guard abs(size.height - panel.frame.height) >= 1 else { return }
            let top = panel.frame.maxY
            panel.setFrame(NSRect(x: panel.frame.minX, y: top - size.height, width: size.width, height: size.height), display: true)
        }
    }

    func close() {
        removeMonitors()
        ControlFocus.shared.reset()
        guard let panel, panel.isVisible else {
            self.panel?.contentView = nil
            onVisibilityChanged?(false)
            return
        }
        panel.orderOut(nil)
        // Drop SwiftUI view hierarchy when closed so idle RSS stays low.
        panel.contentView = nil
        hosting = nil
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
        // Don't take keys a text field needs (logbook search), nor Space and Return while a
        // button has keyboard focus: they press that button.
        let typing = (panel?.firstResponder as? NSTextView) != nil
        guard let key = PanelKey.from(
            keyCode: event.keyCode,
            modifiers: event.modifierFlags,
            characters: event.charactersIgnoringModifiers,
            typing: typing,
            controlFocused: ControlFocus.shared.any
        ) else { return false }
        switch model.handle(key) {
        case .handled:
            return true
        case .ignored:
            return false
        case .closePanel:
            close()
            return true
        }
    }
}

/// A hosting view that reports when its SwiftUI content changes size.
final class FittingHostingView<Content: View>: NSHostingView<Content> {
    var onSizeChange: (() -> Void)?

    override func invalidateIntrinsicContentSize() {
        super.invalidateIntrinsicContentSize()
        onSizeChange?()
    }
}
