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
        case .general: "slider.vertical.3"
        case .notifications: "bell"
        case .logbook: "doc.text"
        case .statusLine: "chevron.right"
        case .doctor: "checkmark"
        }
    }

    /// The n1 sidebar draws these from the design's own paths.
    public var glyph: SettingsGlyph? {
        switch self {
        case .general: .general
        case .logbook: .logbook
        case .statusLine: .statusLine
        case .notifications, .doctor: nil
        }
    }
}

/// Line icons of the settings window, from the n1 design's 24-unit SVG paths.
public enum SettingsGlyph: Sendable, Equatable {
    case general, logbook, statusLine, display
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

    /// `minutes:channels` for `notify_steps`, or nil when no channel is
    /// picked (the model refuses that before saving; no channel is invented).
    /// `focus` is kept as stored: the app hides its chip (no Time Sensitive
    /// entitlement) but doesn't drop a flag set elsewhere.
    public func encoded() -> String? {
        var chs: [String] = []
        if desktop { chs.append("desktop") }
        if slack { chs.append("slack") }
        if chs.isEmpty { return nil }
        if focus { chs.append("focus") }
        return "\(minutes):\(chs.joined(separator: "+"))"
    }
}

/// Words the settings window shows when a value can't be saved
/// (settings.md §5: next to the control, in words).
public enum SettingsWords {
    public static let stepMinutesRange = "Use minutes between 1 and 600"
    public static let stepNeedsChannel = "Pick Mac, Slack or both for each reminder"
    public static func stepTaken(_ minutes: Int) -> String {
        "Another reminder is already at \(minutes) min"
    }
    public static let keepOneStep = "Keep at least one reminder"
    public static let pickTrigger = "Pick at least one"
    public static let cantSave = "Couldn't save: is the agent running?"
    public static let cantLoad = "Couldn't load settings from the agent"
    /// Shown, not offered: a `focus` flag stored in `notify_steps`.
    public static let focusStored = "Marked Through Focus (needs a signed app)"

    // Preview words when no session is waiting (no sample data in code).
    public static let previewFolder = "project"
    public static let previewMission = "what the session is for"
    public static let previewNext = "what comes next"
}

/// The Slack line of the preview, as webhook mode posts it (spec §4).
public struct SlackPreview: Sendable, Equatable {
    public let emoji: String
    public let folder: String
    /// After the bold folder: ` · {mission} — needs you, waiting {wait}`.
    public let tail: String
    public let next: String?
    public let time: String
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
    /// A problem that belongs to no single control (loading, doctor).
    @Published public var validationError: String?
    /// Errors shown next to their control, by setting key (`rules` for the
    /// folder rules, `test_desktop` / `test_slack` for the test buttons).
    @Published public var fieldErrors: [String: String] = [:]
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

    /// The waiting session the preview shows: the first one that needs you
    /// (not a permission prompt), else nil and the preview uses neutral words.
    private var previewSession: Session? {
        let waiting = (appModel?.snapshot.sessions ?? []).filter { $0.group == 1 && $0.state == .needsYou }
        return waiting.first(where: { $0.reason != "permission" }) ?? waiting.first
    }

    private var previewWords: (folder: String, mission: String?, next: String?) {
        guard let s = previewSession else {
            return (SettingsWords.previewFolder, SettingsWords.previewMission, SettingsWords.previewNext)
        }
        let mission = Format.clean(s.mission).trimmingCharacters(in: .whitespaces)
        let next = s.next.map { Format.clean($0).trimmingCharacters(in: .whitespaces) }
        return (s.folder, mission.isEmpty ? nil : mission, (next?.isEmpty ?? true) ? nil : next)
    }

    /// The first ping waits as long as the first reminder step.
    private var previewWait: String {
        Format.age(seconds: Int64((steps.first?.minutes ?? 10) * 60))
    }

    /// The Mac banner of a first ping (spec §2), following `notify_detail`.
    public var previewBanner: BannerPayload {
        let w = previewWords
        let minimal = detailMode == "minimal"
        var body = "Waiting \(previewWait)"
        if !minimal, let next = w.next {
            body += " · Next: \(next)"
        }
        return BannerPayload(
            id: "preview",
            thread: "preview",
            sid: nil,
            title: "\(w.folder) needs you",
            subtitle: minimal ? nil : w.mission,
            body: body,
            category: BannerCategoryID.session.rawValue,
            sound: notifySound == "none" ? nil : notifySound,
            level: "active",
            state: "needs-you",
            kind: "needs-you",
            wait: Int64((steps.first?.minutes ?? 10) * 60),
            folder: w.folder
        )
    }

    /// The Slack message of the same ping (spec §4, webhook mode).
    public var slackPreview: SlackPreview {
        let w = previewWords
        let minimal = detailMode == "minimal"
        let mission = (!minimal ? w.mission : nil).map { " · \($0)" } ?? ""
        let now = appModel?.now ?? Int64(Date().timeIntervalSince1970)
        return SlackPreview(
            emoji: "✋",
            folder: w.folder,
            tail: "\(mission) — needs you, waiting \(previewWait)",
            next: minimal ? nil : w.next.map { "Next: \($0)" },
            time: Format.clock(epoch: now, timeZone: appModel?.timeZone ?? .current)
        )
    }

    /// How the rules card describes a rule. A rule without channels of its
    /// own pings through `notify`.
    public func describe(_ rule: FolderRule) -> String {
        if rule.when == "never" {
            return "Never ping, menu only"
        }
        let chs: [String]
        if let own = rule.channels, !own.isEmpty {
            chs = own
        } else {
            chs = (desktopEnabled ? ["desktop"] : []) + (slackEnabled ? ["slack"] : [])
        }
        if chs.isEmpty {
            return "Ping right away, but no channel is on"
        }
        return "Ping right away, " + chs.map(Format.channelWord).joined(separator: " and ")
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
            validationError = SettingsWords.cantLoad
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

    /// Saves one key through the agent. A refused value shows its words next
    /// to the control and the control goes back to the stored value.
    /// `errorKey` names the control when several share one key (`notify`).
    @discardableResult
    public func setSetting(_ key: String, _ value: String, errorKey: String? = nil) async -> Bool {
        let errKey = errorKey ?? key
        fieldErrors[errKey] = nil
        statusNotice = nil
        guard let client else {
            updateLocalSetting(key: key, value: value)
            return true
        }
        do {
            let stored = try await client.configSet(key: key, value: value)
            updateLocalSetting(key: key, value: stored)
            settings = try await client.configList()
            await appModel?.loadSnapshot()
            return true
        } catch AgentClientError.serverError(_, let msg) {
            fieldErrors[errKey] = msg ?? SettingsWords.cantSave
        } catch {
            fieldErrors[errKey] = SettingsWords.cantSave
        }
        revertToStored()
        return false
    }

    /// Puts every control back to the last values the agent stored.
    private func revertToStored() {
        guard !settings.isEmpty else { return }
        apply(loadedSettings: settings, loadedRules: rules, stats: dataStats)
    }

    private func updateLocalSetting(key: String, value: String) {
        if key == "notify_detail" {
            detailMode = (value == "minimal") ? "minimal" : "mission"
        }
    }

    /// Saves the Mac and Slack toggles (one key, `notify`); a refusal shows
    /// under the toggle that `changed` (`desktop` or `slack`).
    public func saveNotifyChannels(changed: String) async {
        var chs: [String] = []
        if desktopEnabled { chs.append("desktop") }
        if slackEnabled { chs.append("slack") }
        fieldErrors["notify.desktop"] = nil
        fieldErrors["notify.slack"] = nil
        await setSetting(
            "notify",
            chs.isEmpty ? "none" : chs.joined(separator: ","),
            errorKey: "notify.\(changed)"
        )
    }

    public func saveTriggers() async {
        var list: [String] = []
        if onQuestion { list.append("question") }
        if onPermission { list.append("permission") }
        if onBlocked { list.append("blocked") }
        if list.isEmpty {
            fieldErrors["notify_on"] = SettingsWords.pickTrigger
            revertToStored()
            return
        }
        await setSetting("notify_on", list.joined(separator: ","))
    }

    public func stepDailyMax(by delta: Int) async {
        dailyMax += delta
        await setSetting("notify_daily_max", "\(dailyMax)")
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

    private func refuseSteps(_ words: String) {
        fieldErrors["notify_steps"] = words
    }

    /// Moves a step to `minutes`. Refused, with words next to the reminders,
    /// when out of range or when another step already has that minute.
    public func setStepMinutes(id: UUID, to minutes: Int) async {
        guard let idx = steps.firstIndex(where: { $0.id == id }) else { return }
        guard (1...600).contains(minutes) else {
            refuseSteps(SettingsWords.stepMinutesRange)
            return
        }
        if steps.contains(where: { $0.id != id && $0.minutes == minutes }) {
            refuseSteps(SettingsWords.stepTaken(minutes))
            return
        }
        steps[idx].minutes = minutes
        await saveSteps()
    }

    /// Turns a step's Mac or Slack channel on or off; a step keeps at least one.
    public func toggleStepChannel(id: UUID, slack: Bool) async {
        guard let idx = steps.firstIndex(where: { $0.id == id }) else { return }
        var step = steps[idx]
        if slack {
            step.slack.toggle()
        } else {
            step.desktop.toggle()
        }
        guard step.desktop || step.slack else {
            refuseSteps(SettingsWords.stepNeedsChannel)
            return
        }
        steps[idx] = step
        await saveSteps()
    }

    public func saveSteps() async {
        let sorted = steps.sorted { $0.minutes < $1.minutes }
        let encoded = sorted.compactMap { $0.encoded() }
        guard encoded.count == sorted.count else {
            refuseSteps(SettingsWords.stepNeedsChannel)
            revertToStored()
            return
        }
        steps = sorted
        await setSetting("notify_steps", encoded.joined(separator: ","))
    }

    public func addReminderStep() async {
        let nextMin = (steps.map(\.minutes).max() ?? 30) + 30
        guard nextMin <= 600 else {
            refuseSteps(SettingsWords.stepMinutesRange)
            return
        }
        // The new step sends where the step before it sends.
        let last = steps.max(by: { $0.minutes < $1.minutes })
        steps.append(ReminderStepDraft(
            minutes: nextMin,
            desktop: last?.desktop ?? true,
            slack: last?.slack ?? false,
            focus: false
        ))
        await saveSteps()
    }

    public func removeReminderStep(id: UUID) async {
        guard steps.count > 1 else {
            refuseSteps(SettingsWords.keepOneStep)
            return
        }
        steps.removeAll { $0.id == id }
        await saveSteps()
    }

    public func saveRules(_ newRules: [FolderRule]) async {
        fieldErrors["rules"] = nil
        guard let client else {
            rules = newRules
            return
        }
        do {
            try await client.rulesSet(rules: newRules)
            rules = try await client.rulesGet()
            await appModel?.loadSnapshot()
        } catch AgentClientError.serverError(_, let msg) {
            fieldErrors["rules"] = msg ?? SettingsWords.cantSave
        } catch {
            fieldErrors["rules"] = SettingsWords.cantSave
        }
    }

    public func sendTest(channel: String) async {
        let key = "test_\(channel)"
        fieldErrors[key] = nil
        guard let client else {
            statusNotice = "Test sent (\(channel))"
            return
        }
        do {
            try await client.testNotify(channel: channel)
            statusNotice = channel == "slack" ? "Slack test message sent" : "Mac test notification sent"
            await appModel?.loadSnapshot()
        } catch AgentClientError.serverError(let code, _) where code == "no_link" {
            fieldErrors[key] = "Slack isn't set up: run install.sh --notifications"
        } catch {
            fieldErrors[key] = "Couldn't send the test"
        }
    }
}
