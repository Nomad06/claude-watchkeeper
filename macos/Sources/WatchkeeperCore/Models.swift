import Foundation
import SwiftUI

public enum SessionState: String, Codable, Sendable, Equatable, CaseIterable {
    case needsYou = "needs-you"
    case blocked
    case done
    case idle
    case working

    public var order: Int {
        switch self {
        case .needsYou: 0
        case .blocked: 1
        case .done: 2
        case .idle: 3
        case .working: 4
        }
    }

    public var group: Int {
        switch self {
        case .needsYou, .blocked: 1
        case .done: 2
        case .idle: 3
        case .working: 4
        }
    }

    public var spokenWord: String {
        switch self {
        case .needsYou: "needs you"
        case .blocked: "blocked"
        case .done: "done"
        case .idle: "idle"
        case .working: "working"
        }
    }

    public var chipLabel: String {
        switch self {
        case .needsYou: "Needs you"
        case .blocked: "Blocked"
        case .done: "Done"
        case .idle: "Idle"
        case .working: "Working"
        }
    }

    public var color: Color {
        switch self {
        case .needsYou: Tokens.Colors.stateNeedsYou
        case .blocked: Tokens.Colors.stateBlocked
        case .done: Tokens.Colors.stateDone
        case .idle: Tokens.Colors.stateIdle
        case .working: Tokens.Colors.stateWorking
        }
    }
}

public struct SessionTerminal: Codable, Sendable, Equatable {
    public let label: String?
    public let program: String?
    public let tmuxPane: String?

    public enum CodingKeys: String, CodingKey {
        case label
        case program
        case tmuxPane = "tmux_pane"
    }

    public init(label: String? = nil, program: String? = nil, tmuxPane: String? = nil) {
        self.label = label
        self.program = program
        self.tmuxPane = tmuxPane
    }
}

public struct SessionCapabilities: Codable, Sendable, Equatable {
    public let jump: String?
    public let reply: Bool
    public let answer: Bool

    public init(jump: String? = nil, reply: Bool = false, answer: Bool = false) {
        self.jump = jump
        self.reply = reply
        self.answer = answer
    }
}

public struct SessionPermission: Codable, Sendable, Equatable {
    public let tool: String
    public let input: String
    public let alwaysRule: String?
    public let ruleFile: String?

    public enum CodingKeys: String, CodingKey {
        case tool
        case input
        case alwaysRule = "always_rule"
        case ruleFile = "rule_file"
    }

    public init(tool: String, input: String, alwaysRule: String? = nil, ruleFile: String? = nil) {
        self.tool = tool
        self.input = input
        self.alwaysRule = alwaysRule
        self.ruleFile = ruleFile
    }
}

public struct PingSentRecord: Codable, Sendable, Equatable {
    public let level: Int
    public let at: Int64
    public let channels: [String]

    public init(level: Int, at: Int64, channels: [String]) {
        self.level = level
        self.at = at
        self.channels = channels
    }
}

public struct PingNext: Codable, Sendable, Equatable {
    public let level: Int
    public let due: Int64

    public init(level: Int, due: Int64) {
        self.level = level
        self.due = due
    }
}

public struct PingStep: Codable, Sendable, Equatable, Identifiable {
    public let level: Int
    public let minutes: Int
    public let due: Int64
    public let channels: [String]
    public let sentAt: Int64?

    public var id: Int { level }

    public enum CodingKeys: String, CodingKey {
        case level
        case minutes
        case due
        case channels
        case sentAt = "sent_at"
    }

    public init(level: Int, minutes: Int, due: Int64, channels: [String], sentAt: Int64? = nil) {
        self.level = level
        self.minutes = minutes
        self.due = due
        self.channels = channels
        self.sentAt = sentAt
    }
}

public struct SessionPings: Codable, Sendable, Equatable {
    public let sent: [PingSentRecord]
    public let next: PingNext?
    public let steps: [PingStep]

    public init(sent: [PingSentRecord], next: PingNext? = nil, steps: [PingStep]) {
        self.sent = sent
        self.next = next
        self.steps = steps
    }
}

public struct Session: Codable, Sendable, Equatable, Identifiable {
    public let sid: String
    public let short: String?
    public let name: String
    public let folder: String
    public let cwd: String
    public let group: Int
    public let state: SessionState
    public let reason: String
    public let mission: String
    public let next: String?
    public let since: Int64?
    public let stale: Bool
    public let muted: Bool
    public let startedAt: Int64?
    public let stamp: Int64?
    public let logbookDueAt: Int64?
    public let terminal: SessionTerminal?
    public let capabilities: SessionCapabilities
    public let pings: SessionPings?
    public let permission: SessionPermission?
    public let lastReply: String?
    public let lastReplyAt: Int64?
    public let question: String?

    public var id: String { sid }

    public enum CodingKeys: String, CodingKey {
        case sid, short, name, folder, cwd, group, state, reason, mission, next
        case since, stale, muted
        case startedAt = "started_at"
        case stamp
        case logbookDueAt = "logbook_due_at"
        case terminal, capabilities, pings, permission
        case lastReply = "last_reply"
        case lastReplyAt = "last_reply_at"
        case question
    }

    public init(
        sid: String,
        short: String? = nil,
        name: String,
        folder: String,
        cwd: String,
        group: Int? = nil,
        state: SessionState,
        reason: String = "",
        mission: String,
        next: String? = nil,
        since: Int64? = nil,
        stale: Bool = false,
        muted: Bool = false,
        startedAt: Int64? = nil,
        stamp: Int64? = nil,
        logbookDueAt: Int64? = nil,
        terminal: SessionTerminal? = nil,
        capabilities: SessionCapabilities = SessionCapabilities(),
        pings: SessionPings? = nil,
        permission: SessionPermission? = nil,
        lastReply: String? = nil,
        lastReplyAt: Int64? = nil,
        question: String? = nil
    ) {
        self.sid = sid
        self.short = short
        self.name = name
        self.folder = folder
        self.cwd = cwd
        self.group = group ?? state.group
        self.state = state
        self.reason = reason
        self.mission = mission
        self.next = next
        self.since = since
        self.stale = stale
        self.muted = muted
        self.startedAt = startedAt
        self.stamp = stamp
        self.logbookDueAt = logbookDueAt
        self.terminal = terminal
        self.capabilities = capabilities
        self.pings = pings
        self.permission = permission
        self.lastReply = lastReply
        self.lastReplyAt = lastReplyAt
        self.question = question
    }

    public var attachCommand: String? {
        short.map { "claude attach \($0)" }
    }

    public var resumeCommand: String {
        let q = "'" + cwd.replacingOccurrences(of: "'", with: "'\\''") + "'"
        return "cd \(q) && claude -r \(sid)"
    }
}

public struct ChannelRow: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let label: String
    public let on: Bool

    public init(id: String, label: String, on: Bool) {
        self.id = id
        self.label = label
        self.on = on
    }
}

public struct SlackInfo: Codable, Sendable, Equatable {
    public let mode: String
    public let connected: Bool
    public let storedIn: String?
    public let channelName: String?

    public enum CodingKeys: String, CodingKey {
        case mode, connected
        case storedIn = "stored_in"
        case channelName = "channel_name"
    }

    public init(
        mode: String = "webhook",
        connected: Bool = false,
        storedIn: String? = nil,
        channelName: String? = nil
    ) {
        self.mode = mode
        self.connected = connected
        self.storedIn = storedIn
        self.channelName = channelName
    }
}

public struct ScheduledRow: Codable, Sendable, Equatable {
    public let at: Int64
    public let sid: String
    public let folder: String
    public let kind: String
    public let level: Int
    public let minutes: Int
    public let why: String

    public init(at: Int64, sid: String, folder: String, kind: String, level: Int, minutes: Int, why: String) {
        self.at = at
        self.sid = sid
        self.folder = folder
        self.kind = kind
        self.level = level
        self.minutes = minutes
        self.why = why
    }
}

public struct SentRow: Codable, Sendable, Equatable {
    public let at: Int64
    public let sid: String?
    public let folder: String?
    public let state: String?
    public let wait: Int?
    public let channels: [String]
    public let answeredAt: Int64?
    public let isTest: Bool

    public enum CodingKeys: String, CodingKey {
        case at, sid, folder, state, wait, channels
        case answeredAt = "answered_at"
        case isTest = "is_test"
    }

    public init(
        at: Int64,
        sid: String? = nil,
        folder: String? = nil,
        state: String? = nil,
        wait: Int? = nil,
        channels: [String] = [],
        answeredAt: Int64? = nil,
        isTest: Bool = false
    ) {
        self.at = at
        self.sid = sid
        self.folder = folder
        self.state = state
        self.wait = wait
        self.channels = channels
        self.answeredAt = answeredAt
        self.isTest = isTest
    }
}

public struct QuietCatchupRow: Codable, Sendable, Equatable {
    public let at: Int64
    public let sid: String
    public let folder: String

    public init(at: Int64, sid: String, folder: String) {
        self.at = at
        self.sid = sid
        self.folder = folder
    }
}

public struct Signals: Codable, Sendable, Equatable {
    public let pausedUntil: Int64?
    public let quietUntil: Int64?
    public let sentToday: Int
    public let dailyMax: Int
    public let channels: [ChannelRow]
    public let slack: SlackInfo
    public let lastTestAt: Int64?
    public let scheduled: [ScheduledRow]
    public let sent: [SentRow]
    public let quietCatchup: [QuietCatchupRow]

    public enum CodingKeys: String, CodingKey {
        case pausedUntil = "paused_until"
        case quietUntil = "quiet_until"
        case sentToday = "sent_today"
        case dailyMax = "daily_max"
        case channels, slack
        case lastTestAt = "last_test_at"
        case scheduled, sent
        case quietCatchup = "quiet_catchup"
    }

    public static let empty = Signals(
        pausedUntil: nil,
        quietUntil: nil,
        sentToday: 0,
        dailyMax: 20,
        channels: [
            ChannelRow(id: "desktop", label: "Mac", on: true),
            ChannelRow(id: "slack", label: "Slack", on: false),
        ],
        slack: SlackInfo(),
        lastTestAt: nil,
        scheduled: [],
        sent: [],
        quietCatchup: []
    )

    public init(
        pausedUntil: Int64? = nil,
        quietUntil: Int64? = nil,
        sentToday: Int = 0,
        dailyMax: Int = 20,
        channels: [ChannelRow] = [],
        slack: SlackInfo = SlackInfo(),
        lastTestAt: Int64? = nil,
        scheduled: [ScheduledRow] = [],
        sent: [SentRow] = [],
        quietCatchup: [QuietCatchupRow] = []
    ) {
        self.pausedUntil = pausedUntil
        self.quietUntil = quietUntil
        self.sentToday = sentToday
        self.dailyMax = dailyMax
        self.channels = channels
        self.slack = slack
        self.lastTestAt = lastTestAt
        self.scheduled = scheduled
        self.sent = sent
        self.quietCatchup = quietCatchup
    }

    public var channelSummary: String {
        let onLabels = channels.filter(\.on).map(\.label)
        return onLabels.isEmpty ? Copy.channelsOff : onLabels.joined(separator: " + ")
    }
}

public struct Problem: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let severity: String
    public let title: String
    public let detail: String
    public let fixCommand: String?
    public let action: String?

    public enum CodingKeys: String, CodingKey {
        case id, severity, title, detail
        case fixCommand = "fix_command"
        case action
    }

    /// Only `error` problems mean "needs fixing" (red `!`, danger card). `warn` and `info`
    /// show as the m5 "i" cards.
    public var isError: Bool { severity == "error" }

    public init(
        id: String,
        severity: String,
        title: String,
        detail: String,
        fixCommand: String? = nil,
        action: String? = nil
    ) {
        self.id = id
        self.severity = severity
        self.title = title
        self.detail = detail
        self.fixCommand = fixCommand
        self.action = action
    }
}

public struct Snapshot: Codable, Sendable, Equatable {
    public let sessions: [Session]
    public let signals: Signals
    public let problems: [Problem]
    public let truncated: Bool?

    public static let empty = Snapshot(sessions: [], signals: .empty, problems: [])

    public init(
        sessions: [Session],
        signals: Signals,
        problems: [Problem],
        truncated: Bool? = nil
    ) {
        self.sessions = sessions
        self.signals = signals
        self.problems = problems
        self.truncated = truncated
    }
}

public struct LogbookSummary: Codable, Sendable, Equatable {
    public let goal: String?
    public let done: String?
    public let next: String?
    public let blocked: String?

    public init(goal: String? = nil, done: String? = nil, next: String? = nil, blocked: String? = nil) {
        self.goal = goal
        self.done = done
        self.next = next
        self.blocked = blocked
    }
}

public struct LogbookEntry: Codable, Sendable, Equatable, Identifiable {
    public let sid: String
    public let folder: String
    public let cwd: String?
    public let mission: String?
    public let state: String?
    public let reason: String?
    public let next: String?
    public let startedAt: Int64?
    public let endedAt: Int64?
    public let resumeCmd: String
    public let summary: LogbookSummary?
    public let summaryModel: String?

    /// Unique across days: a session can have an idle entry one day and an ended entry the next.
    public var id: String { "\(sid)@\(endedAt ?? startedAt ?? 0)" }

    /// The local day (`yyyy-MM-dd`) the entry belongs to: the day it ended, else the day it started.
    public func day(timeZone: TimeZone) -> String? {
        guard let at = endedAt ?? startedAt else { return nil }
        return Format.dayString(epoch: at, timeZone: timeZone)
    }

    public enum CodingKeys: String, CodingKey {
        case sid, folder, cwd, mission, state, reason, next
        case startedAt = "started_at"
        case endedAt = "ended_at"
        case resumeCmd = "resume_cmd"
        case summary
        case summaryModel = "summary_model"
    }

    public init(
        sid: String,
        folder: String,
        cwd: String? = nil,
        mission: String? = nil,
        state: String? = nil,
        reason: String? = nil,
        next: String? = nil,
        startedAt: Int64? = nil,
        endedAt: Int64? = nil,
        resumeCmd: String,
        summary: LogbookSummary? = nil,
        summaryModel: String? = nil
    ) {
        self.sid = sid
        self.folder = folder
        self.cwd = cwd
        self.mission = mission
        self.state = state
        self.reason = reason
        self.next = next
        self.startedAt = startedAt
        self.endedAt = endedAt
        self.resumeCmd = resumeCmd
        self.summary = summary
        self.summaryModel = summaryModel
    }
}

public struct LogbookDayCount: Codable, Sendable, Equatable, Identifiable {
    public let date: String
    public let entries: Int
    public let done: Int
    public let open: Int

    public var id: String { date }

    public init(date: String, entries: Int, done: Int, open: Int) {
        self.date = date
        self.entries = entries
        self.done = done
        self.open = open
    }
}

public struct HistorySegment: Codable, Sendable, Equatable {
    public let state: String
    public let from: Int64
    public let to: Int64?

    public init(state: String, from: Int64, to: Int64? = nil) {
        self.state = state
        self.from = from
        self.to = to
    }
}

public struct TranscriptTurn: Codable, Sendable, Equatable {
    public let role: String
    public let text: String
    public let at: Int64?

    public init(role: String, text: String, at: Int64? = nil) {
        self.role = role
        self.text = text
        self.at = at
    }
}

public struct DoctorCheck: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let ok: Bool
    public let level: String
    public let title: String
    public let detail: String
    public let fixCommand: String?

    public enum CodingKeys: String, CodingKey {
        case id, ok, level, title, detail
        case fixCommand = "fix_command"
    }

    public init(
        id: String,
        ok: Bool,
        level: String,
        title: String,
        detail: String,
        fixCommand: String? = nil
    ) {
        self.id = id
        self.ok = ok
        self.level = level
        self.title = title
        self.detail = detail
        self.fixCommand = fixCommand
    }
}

public struct JumpResponse: Codable, Sendable, Equatable {
    public let ok: Bool
    public let method: String?
    public let app: String?
    public let front: Bool?
    public let command: String?
    public let copied: Bool?
    public let error: String?
}

public struct OpenTabResponse: Codable, Sendable, Equatable {
    public let ok: Bool
    public let method: String?
    public let error: String?
}

public struct BannerPayload: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let thread: String
    public let sid: String?
    public let title: String
    public let subtitle: String?
    public let body: String
    public let category: String
    public let sound: String?
    public let level: String
    public let state: String
    public let kind: String
    public let wait: Int64
    public let folder: String
    /// Epoch milliseconds after which the agent no longer waits for the ack.
    public let deadlineMs: Int64?

    public enum CodingKeys: String, CodingKey {
        case id, thread, sid, title, subtitle, body, category, sound, level, state, kind, wait, folder
        case deadlineMs = "deadline_ms"
    }

    public init(
        id: String,
        thread: String,
        sid: String? = nil,
        title: String,
        subtitle: String? = nil,
        body: String,
        category: String,
        sound: String? = nil,
        level: String = "active",
        state: String = "needs-you",
        kind: String = "needs-you",
        wait: Int64 = 600,
        folder: String,
        deadlineMs: Int64? = nil
    ) {
        self.id = id
        self.thread = thread
        self.sid = sid
        self.title = title
        self.subtitle = subtitle
        self.body = body
        self.category = category
        self.sound = sound
        self.level = level
        self.state = state
        self.kind = kind
        self.wait = wait
        self.folder = folder
        self.deadlineMs = deadlineMs
    }
}

public struct SettingItem: Codable, Sendable, Equatable, Identifiable {
    public let key: String
    public let value: String
    public let `default`: String
    public let group: String
    public let description: String
    public let changed: Bool

    public var id: String { key }

    public init(
        key: String,
        value: String,
        default: String,
        group: String,
        description: String,
        changed: Bool
    ) {
        self.key = key
        self.value = value
        self.default = `default`
        self.group = group
        self.description = description
        self.changed = changed
    }
}

public struct FolderRule: Codable, Sendable, Equatable, Identifiable {
    public var id: String { "\(folder)-\(when)-\(channels?.joined(separator: ",") ?? "notify")" }
    public var folder: String
    public var when: String
    /// nil: the rule has no channels of its own and uses `notify`
    /// (settings.md §3). `rules_get` sends it as null.
    public var channels: [String]?

    public init(folder: String, when: String, channels: [String]? = nil) {
        self.folder = folder
        self.when = when
        self.channels = channels
    }
}

public struct DataFolderStat: Codable, Sendable, Equatable, Identifiable {
    public let name: String
    public let files: UInt64
    public let bytes: UInt64

    public var id: String { name }

    public init(name: String, files: UInt64, bytes: UInt64) {
        self.name = name
        self.files = files
        self.bytes = bytes
    }
}

public struct DataStats: Codable, Sendable, Equatable {
    public let folders: [DataFolderStat]
    public let totalBytes: UInt64

    public enum CodingKeys: String, CodingKey {
        case folders
        case totalBytes = "total_bytes"
    }

    public init(folders: [DataFolderStat] = [], totalBytes: UInt64 = 0) {
        self.folders = folders
        self.totalBytes = totalBytes
    }
}

public enum Format {
    /// Every control character (C0, DEL, C1) and bidi control becomes a space, as `fmt::clean`
    /// does in Rust, so session text can't reorder or break a line.
    public static func clean(_ text: String) -> String {
        var out = String.UnicodeScalarView()
        for scalar in text.unicodeScalars {
            switch scalar.value {
            case 0x00...0x1F, 0x7F...0x9F, 0x202A...0x202E, 0x2066...0x2069:
                out.append(" ")
            default:
                out.append(scalar)
            }
        }
        return String(out)
    }

    /// A number of minutes in the `12m`, `1h 5m` form (rule 10).
    public static func duration(minutes: Int) -> String {
        age(seconds: Int64(minutes) * 60)
    }

    /// Formats elapsed seconds like `12m`, `1h 5m`, or `0m` (< 60s -> `0m`, matching `fmt::age`).
    public static func age(seconds: Int64) -> String {
        let clamped = max(0, seconds)
        let mins = clamped / 60
        if mins < 60 {
            return "\(mins)m"
        }
        let h = mins / 60
        let m = mins % 60
        return m == 0 ? "\(h)h" : "\(h)h \(m)m"
    }

    public static func minutesSpoken(seconds: Int64) -> String {
        let mins = max(0, seconds) / 60
        if mins == 1 { return "1 minute" }
        if mins < 60 { return "\(mins) minutes" }
        let h = mins / 60
        let m = mins % 60
        let hStr = h == 1 ? "1 hour" : "\(h) hours"
        if m == 0 { return hStr }
        let mStr = m == 1 ? "1 minute" : "\(m) minutes"
        return "\(hStr) \(mStr)"
    }

    /// VoiceOver description required by M4: "docs, needs you, 12 minutes, update API reference".
    public static func voiceOverRow(session: Session, now: Int64) -> String {
        var parts = [clean(session.folder), session.state.spokenWord]
        if let since = session.since {
            parts.append(minutesSpoken(seconds: now - since))
        }
        let mission = clean(session.mission)
        if !mission.isEmpty {
            parts.append(mission)
        }
        return parts.joined(separator: ", ")
    }

    public static func clock(epoch: Int64, timeZone: TimeZone = .current) -> String {
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = timeZone
        fmt.dateFormat = "HH:mm"
        return fmt.string(from: Date(timeIntervalSince1970: TimeInterval(epoch)))
    }

    public static func dayString(epoch: Int64, timeZone: TimeZone = .current) -> String {
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = timeZone
        fmt.dateFormat = "yyyy-MM-dd"
        return fmt.string(from: Date(timeIntervalSince1970: TimeInterval(epoch)))
    }

    public static func dayTitle(dateString: String, todayString: String, timeZone: TimeZone = .current) -> String {
        let parser = DateFormatter()
        parser.locale = Locale(identifier: "en_US_POSIX")
        parser.timeZone = timeZone
        parser.dateFormat = "yyyy-MM-dd"
        guard let date = parser.date(from: dateString) else { return dateString }

        let display = DateFormatter()
        display.locale = Locale(identifier: "en_US_POSIX")
        display.timeZone = timeZone
        display.dateFormat = "EEE d MMM"
        return Copy.dayTitle(display.string(from: date), isToday: dateString == todayString)
    }

    public static func shortDay(dateString: String, timeZone: TimeZone = .current) -> String {
        let parser = DateFormatter()
        parser.locale = Locale(identifier: "en_US_POSIX")
        parser.timeZone = timeZone
        parser.dateFormat = "yyyy-MM-dd"
        guard let date = parser.date(from: dateString) else { return dateString }
        let display = DateFormatter()
        display.locale = Locale(identifier: "en_US_POSIX")
        display.timeZone = timeZone
        display.dateFormat = "d MMM"
        return display.string(from: date)
    }

    public static func shiftDay(dateString: String, byDays delta: Int, timeZone: TimeZone = .current) -> String {
        let parser = DateFormatter()
        parser.locale = Locale(identifier: "en_US_POSIX")
        parser.timeZone = timeZone
        parser.dateFormat = "yyyy-MM-dd"
        guard let date = parser.date(from: dateString) else { return dateString }
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        guard let shifted = cal.date(byAdding: .day, value: delta, to: date) else { return dateString }
        return parser.string(from: shifted)
    }
}
