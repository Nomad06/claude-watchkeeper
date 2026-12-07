import AppKit
import Combine
import Foundation
import UserNotifications
import WatchkeeperCore

/// Bridges `post_notification` / `withdraw_notification` from the agent onto macOS
/// `UNUserNotificationCenter` when running inside a signed `.app` bundle.
@MainActor
final class UserNotificationDriver: NSObject, UNUserNotificationCenterDelegate {
    static var isBundledApp: Bool {
        Bundle.main.bundleURL.pathExtension == "app" && Bundle.main.bundleIdentifier != nil
    }

    private weak var appModel: AppModel?
    private weak var settingsModel: SettingsModel?
    private let onShowPanel: (PanelRoute) -> Void
    private var cancellables = Set<AnyCancellable>()

    init(
        appModel: AppModel,
        settingsModel: SettingsModel,
        onShowPanel: @escaping (PanelRoute) -> Void
    ) {
        self.appModel = appModel
        self.settingsModel = settingsModel
        self.onShowPanel = onShowPanel
        super.init()
    }

    func configure() {
        guard Self.isBundledApp else { return }
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        let categories = Set(BannerCategoryID.allCases.map { cat -> UNNotificationCategory in
            let actions = cat.actions.map { act in
                UNNotificationAction(
                    identifier: act.id.rawValue,
                    title: act.title,
                    options: (act.id == .mute) ? [] : [.foreground]
                )
            }
            return UNNotificationCategory(
                identifier: cat.rawValue,
                actions: actions,
                intentIdentifiers: [],
                options: []
            )
        })
        center.setNotificationCategories(categories)
        Task {
            _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
        }
        // Banners of sessions answered while the agent or the app was not
        // running: remove them once the snapshot shows they no longer wait.
        appModel?.$snapshot
            .map(\.sessions)
            .removeDuplicates()
            .sink { [weak self] sessions in
                self?.reconcile(sessions: sessions)
            }
            .store(in: &cancellables)
    }

    private func session(_ sid: String?) -> Session? {
        guard let sid else { return nil }
        return appModel?.snapshot.sessions.first(where: { $0.sid == sid })
    }

    func post(banner: BannerPayload) {
        guard Self.isBundledApp else { return }
        if settingsModel?.nativeNotifications == "off" {
            // Leave un-acked so the agent falls back to AppleScript cleanly.
            return
        }
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        if banner.isExpired(nowMs: nowMs) {
            // The agent has already shown its own fallback.
            return
        }
        let appearance = MenuBarAppearance.currentFromApp()
        let spec = BannerContentSpec.from(
            payload: banner,
            isDark: appearance == .dark,
            capability: BannerCapability(session: session(banner.sid))
        )

        Task {
            let center = UNUserNotificationCenter.current()
            let notifSettings = await center.notificationSettings()
            guard notifSettings.authorizationStatus == .authorized
                || notifSettings.authorizationStatus == .provisional else {
                return
            }

            let content = UNMutableNotificationContent()
            content.title = spec.title
            if let subtitle = spec.subtitle {
                content.subtitle = subtitle
            }
            content.body = spec.body
            content.threadIdentifier = spec.threadID
            content.categoryIdentifier = spec.category.rawValue
            if let sid = spec.sid {
                content.userInfo = ["sid": sid]
            }
            if let sound = spec.soundName {
                content.sound = UNNotificationSound(named: UNNotificationSoundName("\(sound).aiff"))
            }
            // Time Sensitive needs an entitlement only a Developer ID build has.
            content.interruptionLevel = (banner.level == "passive") ? .passive : .active

            if let tileKind = spec.tileKind,
               let cached = StateTileRenderer.cachedTileURL(kind: tileKind) {
                let copyURL = FileManager.default.temporaryDirectory
                    .appendingPathComponent("wk-attach-\(UUID().uuidString).png")
                if (try? FileManager.default.copyItem(at: cached, to: copyURL)) != nil,
                   let attach = try? UNNotificationAttachment(identifier: "state-tile", url: copyURL, options: nil) {
                    content.attachments = [attach]
                }
            }

            let req = UNNotificationRequest(
                identifier: spec.requestID,
                content: content,
                trigger: nil
            )
            do {
                try await center.add(req)
                let late = await appModel?.ackNotification(id: banner.id) ?? false
                if late {
                    // The agent fell back meanwhile: keep only its banner.
                    center.removeDeliveredNotifications(withIdentifiers: [spec.requestID])
                }
            } catch {
                // Un-acked: the agent falls back to AppleScript after its timeout.
            }
        }
    }

    func withdraw(id: String) {
        guard Self.isBundledApp else { return }
        let center = UNUserNotificationCenter.current()
        center.removeDeliveredNotifications(withIdentifiers: [id])
        center.removePendingNotificationRequests(withIdentifiers: [id])
    }

    private func reconcile(sessions: [Session]) {
        guard Self.isBundledApp else { return }
        Task {
            let center = UNUserNotificationCenter.current()
            let delivered = await center.deliveredNotifications().map { note in
                DeliveredBanner(
                    id: note.request.identifier,
                    sid: note.request.content.userInfo["sid"] as? String,
                    category: note.request.content.categoryIdentifier
                )
            }
            let stale = BannerReconciler.stale(delivered: delivered, sessions: sessions)
            if !stale.isEmpty {
                center.removeDeliveredNotifications(withIdentifiers: stale)
            }
        }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let raw = response.actionIdentifier
        let actionID: String? = raw == UNNotificationDefaultActionIdentifier ? nil : raw
        if raw == UNNotificationDismissActionIdentifier {
            return
        }
        let sid = response.notification.request.content.userInfo["sid"] as? String
        await MainActor.run {
            self.handle(actionID: actionID, sid: sid)
        }
    }

    private func handle(actionID: String?, sid: String?) {
        let current = session(sid)
        let route = BannerRouter.route(
            actionID: actionID,
            sid: sid,
            capability: BannerCapability(session: current)
        )
        switch route {
        case .jump(let sid):
            Task { await self.jumpShowingResult(sid: sid) }
        case .copyAttach(let sid):
            guard let current else { return }
            Task {
                await appModel?.copyAttachCommand(session: current)
                self.show(.detail(sid: sid))
            }
        case .mute(let sid):
            Task { await appModel?.toggleMute(sid: sid, currentMuted: false) }
        case .detail(let sid):
            show(.detail(sid: sid))
        case .logbook:
            show(.logbook)
        case .sessions:
            show(.sessions)
        case .none:
            break
        }
    }

    /// A jump that ends in the fallback (attach command copied, terminal
    /// brought to front) or fails says so in a toast; open the panel so the
    /// toast is seen where it happens.
    private func jumpShowingResult(sid: String) async {
        guard let appModel else { return }
        appModel.toast = nil
        await appModel.jump(sid: sid)
        if appModel.toast != nil {
            show(.detail(sid: sid))
        }
    }

    private func show(_ route: PanelRoute) {
        switch route {
        case .detail(let sid):
            appModel?.openDetail(sid: sid)
        case .logbook:
            appModel?.openPanelTab(.logbook)
        case .sessions:
            appModel?.openPanelTab(.sessions)
        }
        onShowPanel(route)
    }
}
