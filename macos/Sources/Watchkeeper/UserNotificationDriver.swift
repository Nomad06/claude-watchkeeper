import AppKit
import Foundation
import UserNotifications
import WatchkeeperCore

/// Bridges `post_notification` / `dismiss_notification` from the agent onto macOS
/// `UNUserNotificationCenter` when running inside a signed `.app` bundle.
@MainActor
final class UserNotificationDriver: NSObject, UNUserNotificationCenterDelegate {
    static var isBundledApp: Bool {
        Bundle.main.bundleURL.pathExtension == "app" && Bundle.main.bundleIdentifier != nil
    }

    private weak var appModel: AppModel?
    private weak var settingsModel: SettingsModel?
    private let onShowPanel: (PanelRoute) -> Void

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
            let actions: [UNNotificationAction] = cat.actions.map { act in
                switch act.id {
                case .reply:
                    return UNTextInputNotificationAction(
                        identifier: act.id.rawValue,
                        title: act.title,
                        options: [],
                        textInputButtonTitle: "Send",
                        textInputPlaceholder: "Reply to session…"
                    )
                case .deny:
                    return UNNotificationAction(
                        identifier: act.id.rawValue,
                        title: act.title,
                        options: [.destructive]
                    )
                case .allowOnce, .mute:
                    return UNNotificationAction(
                        identifier: act.id.rawValue,
                        title: act.title,
                        options: []
                    )
                case .jump, .show, .logbook:
                    return UNNotificationAction(
                        identifier: act.id.rawValue,
                        title: act.title,
                        options: [.foreground]
                    )
                }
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
    }

    func post(banner: BannerPayload) {
        guard Self.isBundledApp else { return }
        if settingsModel?.nativeNotifications == "off" {
            // Leave un-acked so the agent falls back to AppleScript cleanly.
            return
        }
        let appearance = MenuBarAppearance.currentFromApp()
        let spec = BannerContentSpec.from(payload: banner, isDark: appearance == .dark)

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
            // M5: Time Sensitive requires entitlement; keep `.active` until Developer ID signing.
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
                await appModel?.ackNotification(id: banner.id)
            } catch {
                // Un-acked triggers agent AppleScript fallback after 2s.
            }
        }
    }

    func dismiss(id: String) {
        guard Self.isBundledApp else { return }
        let center = UNUserNotificationCenter.current()
        center.removeDeliveredNotifications(withIdentifiers: [id])
        center.removePendingNotificationRequests(withIdentifiers: [id])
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
        let actionID = response.actionIdentifier
        let sid = response.notification.request.content.userInfo["sid"] as? String
        let userText = (response as? UNTextInputNotificationResponse)?.userText
        await MainActor.run {
            self.handleAction(actionID: actionID, sid: sid, userText: userText)
        }
    }

    private func handleAction(actionID: String, sid: String?, userText: String?) {
        switch actionID {
        case BannerActionID.reply.rawValue:
            if let sid, let text = userText, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Task { await appModel?.sendReply(sid: sid, text: text, via: "banner") }
            }
        case BannerActionID.allowOnce.rawValue:
            if let sid {
                Task { await appModel?.answerPermission(sid: sid, choice: "allow_once", via: "banner") }
            }
        case BannerActionID.deny.rawValue:
            if let sid {
                Task { await appModel?.answerPermission(sid: sid, choice: "deny", via: "banner") }
            }
        case BannerActionID.mute.rawValue:
            if let sid {
                Task { await appModel?.toggleMute(sid: sid, currentMuted: false) }
            }
        case BannerActionID.show.rawValue:
            if let sid {
                appModel?.openDetail(sid: sid)
                onShowPanel(.detail(sid: sid))
            }
        case BannerActionID.logbook.rawValue:
            appModel?.openPanelTab(.logbook)
            onShowPanel(.logbook)
        case BannerActionID.jump.rawValue, UNNotificationDefaultActionIdentifier:
            if let sid {
                Task { await appModel?.jump(sid: sid) }
            }
        default:
            break
        }
    }
}
