import AppKit
import Combine
import ServiceManagement
import WatchkeeperCore

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private var statusItem: NSStatusItem?
    private var appearanceObs: NSKeyValueObservation?
    private var cancellables: Set<AnyCancellable> = []

    private let client = UnixAgentClient()
    private lazy var model = AppModel(client: client)
    private lazy var panelController = PanelController(model: model)
    private var hotKeyManager: HotKeyManager?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.statusItem = item

        if let button = item.button {
            button.target = self
            button.action = #selector(statusBarClicked(_:))
            button.sendAction(on: [.leftMouseUp, .rightMouseUp])
            appearanceObs = button.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
                Task { @MainActor [weak self] in
                    self?.updateStatusItem()
                }
            }
        }

        model.onRequestClose = { [weak self] in
            self?.panelController.close()
        }
        model.onOpenSettings = { [weak self] in
            self?.openSettingsPlaceholder()
        }
        model.onOpenInTerminal = { [weak self] program in
            self?.openTerminal(program: program)
        }

        Publishers.CombineLatest3(model.$snapshot, model.$now, model.$agentReachable)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _, _, _ in
                self?.updateStatusItem()
            }
            .store(in: &cancellables)

        hotKeyManager = HotKeyManager { [weak self] in
            guard let self else { return }
            self.panelController.toggle(anchoredTo: self.statusItem?.button)
        }

        updateStatusItem()
        model.start()
    }

    func applicationWillTerminate(_ notification: Notification) {
        hotKeyManager?.unregister()
        model.stop()
    }

    private func updateStatusItem() {
        guard let button = statusItem?.button else { return }
        let presentation = StatusItemPresentation.resolve(
            snapshot: model.snapshot,
            now: model.now,
            agentReachable: model.agentReachable
        )
        let appearance = MenuBarAppearance.current(for: button.effectiveAppearance)
        button.image = StatusItemRenderer.render(presentation: presentation, appearance: appearance)
        button.imagePosition = .imageOnly
        button.setAccessibilityLabel(presentation.accessibilityLabel)
        button.toolTip = presentation.accessibilityLabel
    }

    @objc private func statusBarClicked(_ sender: NSStatusBarButton) {
        let event = NSApp.currentEvent
        let isRightClick = event?.type == .rightMouseUp
            || (event?.type == .leftMouseUp && event?.modifierFlags.contains(.control) == true)

        if isRightClick {
            if panelController.isOpen {
                panelController.close()
            }
            showContextMenu()
        } else {
            panelController.toggle(anchoredTo: statusItem?.button)
        }
    }

    private func showContextMenu() {
        let menu = NSMenu()
        menu.delegate = self

        let refreshItem = NSMenuItem(title: "Refresh", action: #selector(menuRefresh), keyEquivalent: "r")
        refreshItem.target = self
        menu.addItem(refreshItem)

        let isPaused = (model.snapshot.signals.pausedUntil ?? 0) > model.now
        let pauseTitle = isPaused ? "Resume pings" : "Pause pings 1 hour"
        let pauseAction = isPaused ? #selector(menuResumePings) : #selector(menuPauseHour)
        let pauseItem = NSMenuItem(title: pauseTitle, action: pauseAction, keyEquivalent: "")
        pauseItem.target = self
        menu.addItem(pauseItem)

        menu.addItem(.separator())

        let loginItem = NSMenuItem(title: "Start at login", action: #selector(menuToggleLoginItem), keyEquivalent: "")
        loginItem.target = self
        loginItem.state = (SMAppService.mainApp.status == .enabled) ? .on : .off
        menu.addItem(loginItem)

        let settingsItem = NSMenuItem(title: "Settings…", action: #selector(menuOpenSettings), keyEquivalent: ",")
        settingsItem.target = self
        menu.addItem(settingsItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: "Quit Watchkeeper", action: #selector(menuQuit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        guard let item = statusItem else { return }
        item.menu = menu
        item.button?.performClick(nil)
        item.menu = nil
    }

    @objc private func menuRefresh() {
        Task { await model.refreshNow() }
    }

    @objc private func menuPauseHour() {
        Task { await model.pauseOneHour() }
    }

    @objc private func menuResumePings() {
        Task { await model.resumePings() }
    }

    @objc private func menuToggleLoginItem() {
        do {
            if SMAppService.mainApp.status == .enabled {
                try SMAppService.mainApp.unregister()
                model.showToast("Removed from Login Items")
            } else {
                try SMAppService.mainApp.register()
                model.showToast("Added to Login Items")
            }
        } catch {
            model.showToast("Login item setting requires signed app in Applications")
        }
    }

    @objc private func menuOpenSettings() {
        openSettingsPlaceholder()
    }

    @objc private func menuQuit() {
        NSApp.terminate(nil)
    }

    private func openSettingsPlaceholder() {
        model.showToast("Settings window arrives in M5 (use `watchkeeper tui` for now)")
    }

    private func openTerminal(program: String?) {
        let bundleID: String = switch program {
        case "iTerm.app", "iTerm2", "iterm2":
            "com.googlecode.iterm2"
        case "WezTerm", "wezterm":
            "com.github.wez.wezterm"
        case "kitty":
            "net.kovidgoyal.kitty"
        case "ghostty", "Ghostty":
            "com.mitchellh.ghostty"
        case "WarpTerminal", "Warp":
            "dev.warp.Warp-Stable"
        default:
            "com.apple.Terminal"
        }

        let targetURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleID)
            ?? NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.Terminal")
        guard let url = targetURL else { return }
        let config = NSWorkspace.OpenConfiguration()
        config.activates = true
        NSWorkspace.shared.openApplication(at: url, configuration: config)
        panelController.close()
    }
}
