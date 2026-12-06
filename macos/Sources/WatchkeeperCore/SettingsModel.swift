import Combine
import Foundation

public enum SettingsSection: String, CaseIterable, Sendable, Equatable, Identifiable {
    case general
    case notifications
    case logbook
    case statusLine
    case doctor

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .general: "General"
        case .notifications: "Notifications"
        case .logbook: "Logbook"
        case .statusLine: "Status line"
        case .doctor: "Doctor"
        }
    }

    public var systemImage: String {
        switch self {
        case .general: "slider.horizontal.3"
        case .notifications: "bell"
        case .logbook: "book"
        case .statusLine: "terminal"
        case .doctor: "checkmark"
        }
    }
}

public struct ReminderStepDraft: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public var minutes: Int
    public var desktop: Bool
    public var slack: Bool
    public var focus: Bool

    public init(minutes: Int, desktop: Bool, slack: Bool, focus: Bool) {
        self.minutes = minutes
        self.desktop = desktop
        self.slack = slack
        self.focus = focus
    }

    public func encoded() -> String {
        var chs: [String] = []
        if desktop { chs.append("desktop") }
        if slack { chs.append("slack") }
        if chs.isEmpty { chs.append("desktop") }
        if focus { chs.append("focus") }
        return "\(max(1, minutes)):\(chs.joined(separator: "+"))"
    }
}

@MainActor
public final class SettingsModel: ObservableObject {
    public static let soundOptions = ["Glass", "Ping", "Pop", "Hero", "Morse", "Submarine", "Tink", "none"]
    public static let weekdaysOrder = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
    public static let weekdayLabels: [String: String] = [
        "mon": "Mo", "tue": "Tu", "wed": "We", "thu": "Th",
        "fri": "Fr", "sat": "Sa", "sun": "Su",
    ]

    @Published public var section: SettingsSection = .notifications
    @Published public var settings: [SettingItem] = []
    @Published public var rules: [FolderRule] = []
    @Published public var doctorChecks: [DoctorCheck] = []
    @Published public var dataStats: DataStats = DataStats()
    @Published public var validationError: String?
    @Published public var statusNotice: String?

    // Parsed notification fields
    @Published public var desktopEnabled = true
    @Published public var slackEnabled = false
    @Published public var notifySound = "Glass"
    @Published public var nativeNotifications = "auto"

    @Published public var onQuestion = true
    @Published public var onPermission = true
    @Published public var onBlocked = true
    @Published public var notifyDone = false

    @Published public var quietHoursEnabled = false
    @Published public var quietFrom = 22
    @Published public var quietTo = 8
    @Published public var quietDays: Set<String> = []

    @Published public var steps: [ReminderStepDraft] = [
        ReminderStepDraft(minutes: 10, desktop: true, slack: false, focus: false),
        ReminderStepDraft(minutes: 30, desktop: true, slack: true, focus: false),
        ReminderStepDraft(minutes: 90, desktop: true, slack: true, focus: true),
    ]

    @Published public var dailyMax = 20
    @Published public var detailMode = "mission" // "mission" | "minimal"

    // General / Logbook / Status line fields
    @Published public var replyEnabled = false
    @Published public var staleMinutes = 15
    @Published public var enforceFooter = false
    @Published public var logbookAfter = 60
    @Published public var logbookDays = 30
    @Published public var logbookSummary = "basic"

    private let client: (any AgentTransport)?
    private weak var appModel: AppModel?

    public init(client: (any AgentTransport)? = nil, appModel: AppModel? = nil) {
        self.client = client
        self.appModel = appModel
    }

    public func value(for key: String) -> String {
        settings.first(where: { $0.key == key })?.value ?? ""
    }

    public var signals: Signals {
        appModel?.snapshot.signals ?? .empty
    }

    public var previewBanner: BannerPayload {
        if detailMode == "minimal" {
            return BannerPayload(
                id: "preview",
                thread: "preview",
                sid: nil,
                title: "docs needs you",
                subtitle: nil,
                body: "Waiting 10m",
                category: "WK_SESSION",
                sound: notifySound == "none" ? nil : notifySound,
                level: "active",
                state: "needs-you",
                kind: "needs-you",
                wait: 600,
                folder: "docs"
            )
        }
        return BannerPayload(
            id: "preview",
            thread: "preview",
            sid: nil,
            title: "docs needs you",
            subtitle: "update API reference",
            body: "Waiting 10m · Next: approve the new endpoint table",
            category: "WK_SESSION",
            sound: notifySound == "none" ? nil : notifySound,
            level: "active",
            state: "needs-you",
            kind: "needs-you",
            wait: 600,
            folder: "docs"
        )
    }

    public func loadAll() async {
        guard let client else { return }
        do {
            async let listTask = client.configList()
            async let rulesTask = client.rulesGet()
            async let statsTask = client.dataStats()
            let (loadedSettings, loadedRules, stats) = try await (listTask, rulesTask, statsTask)
            apply(loadedSettings: loadedSettings, loadedRules: loadedRules, stats: stats)
        } catch {
            validationError = "Couldn't load settings from agent"
        }
    }

    public func runDoctor() async {
        guard let client else { return }
        do {
            doctorChecks = try await client.doctor()
        } catch {
            validationError = "Couldn't run doctor checks"
        }
    }

    public func apply(
        loadedSettings: [SettingItem],
        loadedRules: [FolderRule] = [],
        stats: DataStats = DataStats()
    ) {
        settings = loadedSettings
        rules = loadedRules
        dataStats = stats
        let map = Dictionary(uniqueKeysWithValues: loadedSettings.map { ($0.key, $0.value) })

        let notifyVal = map["notify"] ?? "desktop"
        let chs = Set(notifyVal.split(separator: ",").map(String.init))
        desktopEnabled = notifyVal != "none" && (chs.contains("desktop") || chs.contains("macos"))
        slackEnabled = notifyVal != "none" && chs.contains("slack")

        notifySound = map["notify_sound"] ?? "Glass"
        nativeNotifications = map["native_notifications"] ?? "auto"

        let onSet = Set((map["notify_on"] ?? "question,permission,blocked").split(separator: ",").map(String.init))
        onQuestion = onSet.contains("question")
        onPermission = onSet.contains("permission")
        onBlocked = onSet.contains("blocked")
        notifyDone = (map["notify_done"] ?? "0") == "1"

        let qh = map["quiet_hours"] ?? ""
        if let dash = qh.firstIndex(of: "-") {
            let lhs = qh[..<dash].replacingOccurrences(of: ":00", with: "")
            let rhs = qh[qh.index(after: dash)...].replacingOccurrences(of: ":00", with: "")
            if let f = Int(lhs), let t = Int(rhs), f != t {
                quietHoursEnabled = true
                quietFrom = f
                quietTo = t
            } else {
                quietHoursEnabled = false
            }
        } else {
            quietHoursEnabled = false
        }

        let qdays = map["quiet_all_day"] ?? ""
        quietDays = Set(qdays.split(separator: ",").map(String.init))

        steps = Self.parseSteps(
            rawSteps: map["notify_steps"] ?? "",
            notifyAfter: Int(map["notify_after"] ?? "10") ?? 10,
            notifyRepeat: map["notify_repeat"] ?? "30,90",
            desktopDefault: desktopEnabled,
            slackDefault: slackEnabled
        )

        dailyMax = Int(map["notify_daily_max"] ?? "20") ?? 20
        detailMode = (map["notify_detail"] == "minimal") ? "minimal" : "mission"

        replyEnabled = (map["reply"] ?? "0") == "1"
        staleMinutes = Int(map["stale_minutes"] ?? "15") ?? 15
        enforceFooter = (map["enforce_footer"] ?? "0") == "1"
        logbookAfter = Int(map["logbook_after"] ?? "60") ?? 60
        logbookDays = Int(map["logbook_days"] ?? "30") ?? 30
        logbookSummary = (map["logbook_summary"] == "ai") ? "ai" : "basic"
    }

    public static func parseSteps(
        rawSteps: String,
        notifyAfter: Int,
        notifyRepeat: String,
        desktopDefault: Bool,
        slackDefault: Bool
    ) -> [ReminderStepDraft] {
        let trimmed = rawSteps.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            let parsed = trimmed.split(separator: ",").compactMap { entry -> ReminderStepDraft? in
                let parts = entry.split(separator: ":", maxSplits: 1)
                guard parts.count == 2, let m = Int(parts[0]) else { return nil }
                let tags = Set(parts[1].split(separator: "+").map(String.init))
                return ReminderStepDraft(
                    minutes: max(1, m),
                    desktop: tags.contains("desktop"),
                    slack: tags.contains("slack"),
                    focus: tags.contains("focus")
                )
            }
            if !parsed.isEmpty {
                return parsed.sorted { $0.minutes < $1.minutes }
            }
        }
        var mins: [Int] = [max(1, notifyAfter)]
        for part in notifyRepeat.split(separator: ",") {
            if let m = Int(part), m >= 1, !mins.contains(m) {
                mins.append(m)
            }
        }
        let d = desktopDefault || !slackDefault
        return mins.sorted().map { ReminderStepDraft(minutes: $0, desktop: d, slack: slackDefault, focus: false) }
    }

    public func setSetting(_ key: String, _ value: String) async {
        validationError = nil
        guard let client else {
            updateLocalSetting(key: key, value: value)
            return
        }
        do {
            let stored = try await client.configSet(key: key, value: value)
            updateLocalSetting(key: key, value: stored)
            let updated = try await client.configList()
            settings = updated
            await appModel?.loadSnapshot()
        } catch AgentClientError.serverError(_, let msg) {
            validationError = msg ?? "Invalid value for \(key)"
        } catch {
            validationError = "Couldn't save \(key)"
        }
    }

    private func updateLocalSetting(key: String, value: String) {
        if key == "notify_detail" {
            detailMode = (value == "minimal") ? "minimal" : "mission"
        } else if key == "reply" {
            replyEnabled = (value == "1")
        }
    }

    public func saveNotifyChannels() async {
        var chs: [String] = []
        if desktopEnabled { chs.append("desktop") }
        if slackEnabled { chs.append("slack") }
        await setSetting("notify", chs.isEmpty ? "none" : chs.joined(separator: ","))
    }

    public func saveTriggers() async {
        var list: [String] = []
        if onQuestion { list.append("question") }
        if onPermission { list.append("permission") }
        if onBlocked { list.append("blocked") }
        if list.isEmpty {
            validationError = "Pick at least one trigger"
            onQuestion = true
            list.append("question")
        }
        await setSetting("notify_on", list.joined(separator: ","))
    }

    public func saveQuietHours() async {
        if !quietHoursEnabled {
            await setSetting("quiet_hours", "")
        } else {
            let to = quietTo == quietFrom ? ((quietFrom + 1) % 24) : quietTo
            quietTo = to
            await setSetting("quiet_hours", "\(quietFrom)-\(to)")
        }
    }

    public func toggleQuietDay(_ day: String) async {
        if quietDays.contains(day) {
            quietDays.remove(day)
        } else {
            quietDays.insert(day)
        }
        let ordered = Self.weekdaysOrder.filter { quietDays.contains($0) }
        await setSetting("quiet_all_day", ordered.joined(separator: ","))
    }

    public func saveSteps() async {
        let sorted = steps.sorted { $0.minutes < $1.minutes }
        // Deduplicate minute values cleanly while keeping order
        var seenMins = Set<Int>()
        var deduped: [ReminderStepDraft] = []
        for var s in sorted {
            var m = max(1, s.minutes)
            while seenMins.contains(m) { m += 1 }
            seenMins.insert(m)
            s.minutes = m
            deduped.append(s)
        }
        steps = deduped
        await setSetting("notify_steps", deduped.map { $0.encoded() }.joined(separator: ","))
    }

    public func addReminderStep() async {
        let nextMin = (steps.map(\.minutes).max() ?? 30) + 30
        steps.append(ReminderStepDraft(minutes: nextMin, desktop: true, slack: slackEnabled, focus: false))
        await saveSteps()
    }

    public func removeReminderStep(id: UUID) async {
        guard steps.count > 1 else {
            validationError = "Keep at least one reminder step"
            return
        }
        steps.removeAll { $0.id == id }
        await saveSteps()
    }

    public func saveRules(_ newRules: [FolderRule]) async {
        validationError = nil
        guard let client else {
            rules = newRules
            return
        }
        do {
            try await client.rulesSet(rules: newRules)
            rules = try await client.rulesGet()
            await appModel?.loadSnapshot()
        } catch AgentClientError.serverError(_, let msg) {
            validationError = msg ?? "Couldn't save folder rules"
        } catch {
            validationError = "Couldn't save folder rules"
        }
    }

    public func sendTest(channel: String) async {
        guard let client else {
            statusNotice = "Test sent (\(channel))"
            return
        }
        do {
            try await client.testNotify(channel: channel)
            statusNotice = channel == "slack" ? "Slack test message sent" : "Mac test notification sent"
            await appModel?.loadSnapshot()
        } catch AgentClientError.serverError(let code, _) where code == "no_link" {
            validationError = "Slack webhook not configured (run install.sh --notifications)"
        } catch {
            validationError = "Couldn't send \(channel) test notification"
        }
    }
}
