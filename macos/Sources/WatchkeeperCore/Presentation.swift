import CoreGraphics
import Foundation

// The pure layer between the agent's data and the views: which words, which order, which
// controls. Views only lay these out, so the rules here carry the unit tests.

/// The color of a row's age (`m2`): orange once stale, amber while waiting, dim otherwise.
public enum AgeTone: Equatable, Sendable {
    case accent
    case stale
    case dim
}

/// The second line of a waiting row (`m2`), from `reason` and the transcript fields (spec §1, §4).
public enum DetailLine: Equatable, Sendable {
    case asks(String)
    case wantsToRun(String)
    case permissionUnknown
    case blocked(String)
}

/// A button on a waiting row. Reply, Allow once and Deny stay hidden until M9 (rule 3).
public enum RowAction: Equatable, Hashable, Sendable {
    case jump
    case copyAttach
    case details
    case more
    case mute(muted: Bool)
}

/// The `⋯` menu (native plan Part A item 6).
public enum MoreAction: Equatable, Hashable, Sendable {
    case copyAttach
    case copyResume
    case mute(muted: Bool)
    case openFolder
}

/// A button in session detail (`m3`).
public enum DetailAction: Equatable, Hashable, Sendable {
    case jump
    case mute(muted: Bool)
    case copyAttach
    case copyResume
}

public struct SessionRow: Equatable, Identifiable, Sendable {
    public let session: Session
    public let detail: DetailLine?
    public let next: String?
    public let age: String?
    public let ageTone: AgeTone
    public let pings: String?
    /// Waiting rows show their second line and buttons; done, idle and working rows are one line.
    public let expanded: Bool
    public let actions: [RowAction]
    public let more: [MoreAction]
    public let voiceOver: String

    public var id: String { session.sid }
    public var folder: String { Format.clean(session.folder) }
    public var mission: String { Format.clean(session.mission) }
}

public struct SessionGroup: Equatable, Identifiable, Sendable {
    public let group: Int
    public let rows: [SessionRow]
    public var id: Int { group }
    public var title: String { Copy.groupTitle(group) }
}

public struct PingTile: Equatable, Sendable {
    public let title: String
    public let meta: String
    public let sent: Bool
}

public struct HistoryBar: Equatable, Sendable {
    public struct Part: Equatable, Sendable {
        public let state: String
        public let seconds: Int64
    }
    public let since: String
    public let parts: [Part]
    /// One entry per state, in order of first appearance: "Working 22m", "Waiting on you 12m".
    public let legend: [String]
}

/// What session detail (`m3a`, `m3b`) shows for one session.
public struct DetailModel: Equatable, Sendable {
    public let session: Session
    public let isPermission: Bool
    public let chip: String
    public let chipState: SessionState
    public let terminalLabel: String?
    public let cardLabel: String?
    public let cardText: String?
    public let cardNext: String?
    public let commandTool: String?
    public let commandInput: String?
    public let commandFolder: String?
    public let why: String?
    public let actions: [DetailAction]
    public let permissionAction: DetailAction?
    public let pingTiles: [PingTile]
}

/// Where the Settings… controls lead until the settings window exists (M5): a notice with the
/// command that changes the setting, and a button that copies it.
public enum SettingsNotice: Equatable, Sendable {
    case general
    case quietHours
    case slack

    public var title: String {
        switch self {
        case .general: Copy.settingsNoticeTitle
        case .quietHours: Copy.quietNoticeTitle
        case .slack: Copy.slackNoticeTitle
        }
    }

    public var detail: String {
        switch self {
        case .general: Copy.settingsNoticeDetail
        case .quietHours: Copy.quietNoticeDetail
        case .slack: Copy.slackNoticeDetail
        }
    }

    public var command: String {
        switch self {
        case .general: Copy.settingsNoticeCommand
        case .quietHours: Copy.quietNoticeCommand
        case .slack: Copy.slackNoticeCommand
        }
    }
}

/// A card at the top of the Sessions view (`m5`).
public enum PanelCard: Equatable, Sendable {
    case agentDown
    case problem(Problem)
    case notice(SettingsNotice)
    case paused(until: String, left: String)
    case dailyLimit(max: Int)
    case quiet(until: String, catchup: String?, canNotify: Bool)
}

public struct LogbookCard: Equatable, Sendable {
    public struct Field: Equatable, Sendable {
        public let label: String
        public let value: String
        public let dim: Bool
    }
    public let fields: [Field]
    public let writtenBy: String?
}

public struct LogbookBar: Equatable, Identifiable, Sendable {
    public let date: String
    public let count: Int
    public let height: CGFloat
    public let selected: Bool
    public var id: String { date }
}

public enum Presentation {
    // MARK: Sessions (m2)

    /// The four groups of spec §1, in the agent's order (the agent already sorts; the app never
    /// re-sorts). Empty groups are left out.
    public static func groups(_ sessions: [Session], now: Int64) -> [SessionGroup] {
        (1...4).compactMap { g in
            let rows = sessions.filter { $0.group == g }.map { row($0, now: now) }
            return rows.isEmpty ? nil : SessionGroup(group: g, rows: rows)
        }
    }

    public static func row(_ s: Session, now: Int64) -> SessionRow {
        let waiting = s.group == 1
        let sent = s.pings?.sent.count ?? 0
        return SessionRow(
            session: s,
            detail: waiting ? detailLine(s) : nil,
            next: waiting ? nextLine(s) : nil,
            age: s.since.map { Format.age(seconds: now - $0) },
            ageTone: ageTone(s),
            pings: waiting && sent > 0 ? Copy.pings(sent) : nil,
            expanded: waiting,
            actions: rowActions(s),
            more: moreActions(s),
            voiceOver: Format.voiceOverRow(session: s, now: now)
        )
    }

    public static func ageTone(_ s: Session) -> AgeTone {
        if s.stale { return .stale }
        return s.group == 1 ? .accent : .dim
    }

    public static func isPermission(_ s: Session) -> Bool {
        s.state == .needsYou && s.reason == "permission"
    }

    /// Spec §1 and §4: `reason` is `permission`, `question` or `""`; it is never shown as is.
    public static func detailLine(_ s: Session) -> DetailLine? {
        switch s.state {
        case .needsYou:
            if s.reason == "permission" {
                guard let p = s.permission, !p.input.isEmpty else { return .permissionUnknown }
                return .wantsToRun(command(p))
            }
            let q = Format.clean(s.question ?? "").trimmingCharacters(in: .whitespaces)
            return q.isEmpty ? nil : .asks(q)
        case .blocked:
            let n = Format.clean(s.next ?? "").trimmingCharacters(in: .whitespaces)
            return n.isEmpty ? nil : .blocked(n)
        default:
            return nil
        }
    }

    /// "Next: …" under a question (`m2` docs row). A permission row and a blocked row don't
    /// repeat it: a blocked row already says what blocks it.
    public static func nextLine(_ s: Session) -> String? {
        guard s.state == .needsYou, s.reason != "permission" else { return nil }
        let n = Format.clean(s.next ?? "").trimmingCharacters(in: .whitespaces)
        return n.isEmpty ? nil : n
    }

    /// `Bash` shows its command alone; another tool shows its name first.
    public static func command(_ p: SessionPermission) -> String {
        let input = Format.clean(p.input)
        return p.tool == "Bash" || p.tool.isEmpty ? input : "\(Format.clean(p.tool)) \(input)"
    }

    /// Jump when an adapter works for this session; else the attach command, but only when
    /// `short` is known (rule 3). Else nothing.
    public static func primaryAction(_ s: Session) -> RowAction? {
        if s.capabilities.jump != nil { return .jump }
        if s.attachCommand != nil { return .copyAttach }
        return nil
    }

    public static func rowActions(_ s: Session) -> [RowAction] {
        guard s.group == 1 else { return [] }
        var out: [RowAction] = []
        if let p = primaryAction(s) { out.append(p) }
        switch s.state {
        case .blocked:
            out.append(.mute(muted: s.muted))
        default:
            out.append(isPermission(s) ? .details : .more)
        }
        return out
    }

    public static func moreActions(_ s: Session) -> [MoreAction] {
        var out: [MoreAction] = []
        if s.attachCommand != nil { out.append(.copyAttach) }
        out.append(.copyResume)
        out.append(.mute(muted: s.muted))
        if !s.cwd.isEmpty { out.append(.openFolder) }
        return out
    }

    public static func waitingCount(_ sessions: [Session]) -> Int {
        sessions.filter { $0.group == 1 }.count
    }

    /// The oldest wait in group 1 (spec §1 "Longest wait").
    public static func longestWait(_ sessions: [Session], now: Int64) -> String? {
        sessions.filter { $0.group == 1 }.compactMap(\.since).min().map { Format.age(seconds: now - $0) }
    }

    public static func subtitle(_ sessions: [Session], now: Int64) -> String {
        Copy.sessionsSubtitle(
            total: sessions.count,
            waiting: waitingCount(sessions),
            longest: longestWait(sessions, now: now)
        )
    }

    /// The next scheduled ping: its time and folder (`m2` footer).
    public static func nextPing(_ signals: Signals) -> ScheduledRow? {
        signals.scheduled.filter { $0.kind == "ping" }.min { $0.at < $1.at }
    }

    // MARK: Cards (m5)

    public static func cards(
        snapshot: Snapshot,
        now: Int64,
        agentReachable: Bool,
        notice: SettingsNotice?,
        timeZone: TimeZone
    ) -> [PanelCard] {
        var out: [PanelCard] = []
        if !agentReachable {
            out.append(.agentDown)
        } else {
            let errors = snapshot.problems.filter(\.isError)
            let others = snapshot.problems.filter { !$0.isError }
            out += (errors + others).map(PanelCard.problem)
        }
        if let notice { out.append(.notice(notice)) }
        guard agentReachable else { return out }
        let s = snapshot.signals
        if let until = s.pausedUntil, until > now {
            out.append(.paused(
                until: Format.clock(epoch: until, timeZone: timeZone),
                left: Format.age(seconds: until - now)
            ))
        }
        if dailyLimitReached(s) {
            out.append(.dailyLimit(max: s.dailyMax))
        }
        if let until = s.quietUntil, until > now {
            let clock = Format.clock(epoch: until, timeZone: timeZone)
            let folders = s.quietCatchup.map { Format.clean($0.folder) }
            out.append(.quiet(
                until: clock,
                catchup: Copy.quietCatchup(folders, clock),
                canNotify: !notifyAnywayTargets(snapshot: snapshot, now: now).isEmpty
            ))
        }
        return out
    }

    public static func dailyLimitReached(_ s: Signals) -> Bool {
        s.dailyMax > 0 && s.sentToday >= s.dailyMax
    }

    /// The sessions "Notify me anyway" would ping: each waiting in the quiet catch-up list,
    /// unmuted, while nothing else (pause, daily cap) would refuse it. Empty hides the button.
    public static func notifyAnywayTargets(snapshot: Snapshot, now: Int64) -> [Session] {
        let s = snapshot.signals
        guard let quiet = s.quietUntil, quiet > now else { return [] }
        if let paused = s.pausedUntil, paused > now { return [] }
        if dailyLimitReached(s) { return [] }
        let sids = Set(s.quietCatchup.map(\.sid))
        return snapshot.sessions.filter { sids.contains($0.sid) && $0.group == 1 && !$0.muted }
    }

    /// The buttons of a problem card (`m5` needs fixing). An error card copies its fix and runs
    /// the checks again; an `i` card has at most a link.
    public enum ProblemButton: Equatable, Sendable {
        case copyCommand(String)
        case runChecks
        case connectSlack
    }

    /// An error card has buttons: its fix to copy, then "Run checks". A warn or info card (the
    /// grey `i`) has at most one link: "Connect Slack again", or "Copy command" for its fix. Its
    /// `doctor` action gets no link, as in `m5` ("2 sessions started before install").
    public static func problemButtons(_ p: Problem) -> [ProblemButton] {
        let fix = p.fixCommand.flatMap { $0.isEmpty ? nil : $0 }
        if p.action == "slack_setup" { return [.connectSlack] }
        if p.isError {
            return (fix.map { [ProblemButton.copyCommand($0)] } ?? []) + [.runChecks]
        }
        if p.action == "copy", let fix { return [.copyCommand(fix)] }
        return []
    }

    // MARK: Detail (m3)

    public static func detail(
        _ s: Session,
        now: Int64,
        timeZone: TimeZone
    ) -> DetailModel {
        let permission = isPermission(s)
        let age = s.since.map { Format.age(seconds: now - $0) }
        let word = permission ? Copy.chipPermission : Copy.stateWord(s.state)
        let reply = s.lastReply.map(Format.clean).flatMap { $0.isEmpty ? nil : $0 }
        let question = s.question.map(Format.clean).flatMap { $0.isEmpty ? nil : $0 }
        let clock = s.lastReplyAt.map { Format.clock(epoch: $0, timeZone: timeZone) }
        let asked = s.state == .needsYou && !permission
        let next = Format.clean(s.next ?? "").trimmingCharacters(in: .whitespaces)
        var actions: [DetailAction] = []
        if s.capabilities.jump != nil { actions.append(.jump) }
        actions.append(.mute(muted: s.muted))
        if s.attachCommand != nil { actions.append(.copyAttach) }
        actions.append(.copyResume)
        let permissionAction: DetailAction? =
            s.capabilities.jump != nil ? .jump : (s.attachCommand != nil ? .copyAttach : nil)
        return DetailModel(
            session: s,
            isPermission: permission,
            chip: age.map { Copy.chip(word, $0) } ?? word,
            chipState: s.state,
            terminalLabel: s.terminal?.label.map(Format.clean),
            cardLabel: permission ? nil : Copy.cardLabel(asked ? Copy.claudeAsked : Copy.lastReply, clock: clock),
            cardText: permission ? nil : (reply ?? question),
            cardNext: permission || next.isEmpty ? nil : next,
            commandTool: permission ? s.permission.map { Format.clean($0.tool) } : nil,
            commandInput: permission ? s.permission.map { Format.clean($0.input) } : nil,
            commandFolder: permission ? Format.clean(s.folder) : nil,
            why: permission ? reply : nil,
            actions: actions,
            permissionAction: permissionAction,
            pingTiles: pingTiles(s, timeZone: timeZone)
        )
    }

    public static func pingTiles(_ s: Session, timeZone: TimeZone) -> [PingTile] {
        guard let pings = s.pings else { return [] }
        return pings.steps.map { step in
            if let at = step.sentAt {
                let channels = (pings.sent.first { $0.level == step.level }?.channels ?? step.channels)
                    .map(Copy.channelWord)
                return PingTile(
                    title: Copy.pingSent(step.minutes),
                    meta: Copy.pingSentMeta(Format.clock(epoch: at, timeZone: timeZone), channels),
                    sent: true
                )
            }
            return PingTile(
                title: Copy.pingStep(step.minutes),
                meta: Copy.pingAt(Format.clock(epoch: step.due, timeZone: timeZone)),
                sent: false
            )
        }
    }

    public static func history(_ segments: [HistorySegment], now: Int64, timeZone: TimeZone) -> HistoryBar? {
        guard let first = segments.first else { return nil }
        let parts = segments.map { HistoryBar.Part(state: $0.state, seconds: max(0, ($0.to ?? now) - $0.from)) }
        var order: [String] = []
        var totals: [String: Int64] = [:]
        for p in parts {
            if totals[p.state] == nil { order.append(p.state) }
            totals[p.state, default: 0] += p.seconds
        }
        return HistoryBar(
            since: Copy.since(Format.clock(epoch: first.from, timeZone: timeZone)),
            parts: parts.filter { $0.seconds > 0 },
            legend: order.map { "\(Copy.historyWord($0)) \(Format.age(seconds: totals[$0] ?? 0))" }
        )
    }

    // MARK: Logbook (m4)

    public static func timeSpan(_ e: LogbookEntry, timeZone: TimeZone) -> String {
        let a = e.startedAt.map { Format.clock(epoch: $0, timeZone: timeZone) } ?? "?"
        let b = e.endedAt.map { Format.clock(epoch: $0, timeZone: timeZone) } ?? "?"
        return "\(a) – \(b)"
    }

    /// `done` and `ended` entries get the check; any other state is "still open" with its glyph.
    public static func entryIsDone(_ e: LogbookEntry) -> Bool {
        e.state == "done" || e.state == "ended"
    }

    public static func entryState(_ e: LogbookEntry) -> SessionState? {
        e.state.flatMap(SessionState.init(rawValue:))
    }

    /// With an AI summary: Goal, Done, Next, Blocked and who wrote it. With the basic summary
    /// (native plan Part A item 6): Goal = mission and Next = next only.
    public static func logbookCard(_ e: LogbookEntry) -> LogbookCard {
        func clean(_ s: String?) -> String? {
            let t = Format.clean(s ?? "").trimmingCharacters(in: .whitespaces)
            return t.isEmpty ? nil : t
        }
        var fields: [LogbookCard.Field] = []
        if let sum = e.summary {
            if let v = clean(sum.goal) ?? clean(e.mission) { fields.append(.init(label: Copy.summaryGoal, value: v, dim: false)) }
            if let v = clean(sum.done) { fields.append(.init(label: Copy.summaryDone, value: v, dim: false)) }
            if let v = clean(sum.next) ?? clean(e.next) { fields.append(.init(label: Copy.summaryNext, value: v, dim: false)) }
            if let v = clean(sum.blocked) { fields.append(.init(label: Copy.summaryBlocked, value: v, dim: true)) }
            return LogbookCard(fields: fields, writtenBy: clean(e.summaryModel).map(Copy.summaryWrittenBy))
        }
        if let v = clean(e.mission) { fields.append(.init(label: Copy.summaryGoal, value: v, dim: false)) }
        if let v = clean(e.next) { fields.append(.init(label: Copy.summaryNext, value: v, dim: false)) }
        return LogbookCard(fields: fields, writtenBy: nil)
    }

    /// 14 bars ending today. The tallest day is 30 pt; an empty day is a 2 pt line (`m4`).
    public static func barLabel(_ bar: LogbookBar, today: String, timeZone: TimeZone) -> String {
        Copy.barLabel(Format.dayTitle(dateString: bar.date, todayString: today, timeZone: timeZone), count: bar.count)
    }

    public static func bars(
        days: [LogbookDayCount],
        today: String,
        selected: String,
        timeZone: TimeZone,
        maxHeight: CGFloat,
        emptyHeight: CGFloat,
        minHeight: CGFloat
    ) -> [LogbookBar] {
        let counts = Dictionary(days.map { ($0.date, $0.entries) }, uniquingKeysWith: { a, _ in a })
        let dates = (0..<14).map { Format.shiftDay(dateString: today, byDays: $0 - 13, timeZone: timeZone) }
        let top = max(1, dates.map { counts[$0] ?? 0 }.max() ?? 1)
        return dates.map { d in
            let c = counts[d] ?? 0
            let h = c == 0 ? emptyHeight : max(minHeight, (maxHeight * CGFloat(c) / CGFloat(top)).rounded())
            return LogbookBar(date: d, count: c, height: h, selected: d == selected)
        }
    }
}
