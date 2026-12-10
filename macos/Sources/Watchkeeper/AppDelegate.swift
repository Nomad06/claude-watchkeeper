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
    private lazy var model = AppModel(client: client, pasteboard: SystemPasteboard(), system: SystemWorkspace())
    private lazy var settingsModel = SettingsModel(client: client, appModel: model)
    private lazy var panelController = PanelController(model: model)
    private lazy var settingsWindowController = SettingsWindowController(settingsModel: settingsModel, appModel: model)
    private var notificationDriver: UserNotificationDriver?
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

        let driver = UserNotificationDriver(
            appModel: model,
            settingsModel: settingsModel,
            onShowPanel: { [weak self] _ in
                guard let self else { return }
                if !self.panelController.isOpen {
                    self.panelController.open(anchoredTo: self.statusItem?.button)
                }
            }
        )
        driver.configure()
        self.notificationDriver = driver

        model.onRequestClose = { [weak self] in
            self?.panelController.close()
        }
        model.onRequestOpen = { [weak self] in
            guard let self, !self.panelController.isOpen else { return }
            self.panelController.open(anchoredTo: self.statusItem?.button)
        }
        model.onOpenSettings = { [weak self] section in
            self?.openSettingsWindow(section: section)
        }
        model.onPostNotification = { [weak self] banner in
            self?.notificationDriver?.post(banner: banner)
        }
        model.onWithdrawNotification = { [weak self] id in
            self?.notificationDriver?.withdraw(id: id)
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
        Task { await settingsModel.loadAll() }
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

    /// `m1`: right-click offers pause 1 hour, open in Terminal and settings.
    private func showContextMenu() {
        let menu = NSMenu()
        menu.delegate = self
        // Items are enabled by hand (Pause and Settings… need the agent); AppKit would enable them
        // all again.
        menu.autoenablesItems = false

        let pauseItem = model.isPaused
            ? NSMenuItem(title: Copy.menuResumePings, action: #selector(menuResumePings), keyEquivalent: "")
            : NSMenuItem(title: Copy.menuPauseOneHour, action: #selector(menuPauseHour), keyEquivalent: "")
        pauseItem.target = self
        pauseItem.isEnabled = model.agentReachable
        menu.addItem(pauseItem)

        let terminalItem = NSMenuItem(title: Copy.menuOpenInTerminal, action: #selector(menuOpenInTerminal), keyEquivalent: "")
        terminalItem.target = self
        menu.addItem(terminalItem)

        let settingsItem = NSMenuItem(title: Copy.menuSettings, action: #selector(menuOpenSettings), keyEquivalent: ",")
        settingsItem.target = self
        settingsItem.isEnabled = model.canOpenSettings
        menu.addItem(settingsItem)

        menu.addItem(.separator())

        let loginItem = NSMenuItem(title: Copy.menuStartAtLogin, action: #selector(menuToggleLoginItem), keyEquivalent: "")
        loginItem.target = self
        loginItem.state = (SMAppService.mainApp.status == .enabled) ? .on : .off
        menu.addItem(loginItem)

        let quitItem = NSMenuItem(title: Copy.menuQuit, action: #selector(menuQuit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        guard let item = statusItem else { return }
        item.menu = menu
        item.button?.performClick(nil)
        item.menu = nil
    }

    @objc private func menuPauseHour() {
        Task { await model.pauseOneHour() }
    }

    @objc private func menuResumePings() {
        Task { await model.resumePings() }
    }

    @objc private func menuOpenInTerminal() {
        model.openInTerminal()
    }

    @objc private func menuOpenSettings() {
        model.openSettings()
    }

    @objc private func menuToggleLoginItem() {
        do {
            if SMAppService.mainApp.status == .enabled {
                try SMAppService.mainApp.unregister()
                model.showToast(Copy.loginItemOff)
            } else {
                try SMAppService.mainApp.register()
                model.showToast(Copy.loginItemOn)
            }
        } catch {
            model.showToast(Copy.loginItemFailed)
        }
        if !panelController.isOpen {
            panelController.open(anchoredTo: statusItem?.button)
        }
    }

    @objc private func menuQuit() {
        NSApp.terminate(nil)
    }

    /// Settings… (`n1`): the settings window, in place of the panel; on `section` when given
    /// ("Change hours" opens Notifications), else where it was.
    private func openSettingsWindow(section: SettingsSection?) {
        if panelController.isOpen {
            panelController.close()
        }
        if let section {
            settingsModel.section = section
        }
        settingsWindowController.show()
    }
}
