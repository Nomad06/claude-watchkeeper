import Foundation
@testable import WatchkeeperCore

/// The sample data of `docs/design/menubar/m1`–`m5` (rule 2: sample data lives in tests).
/// All times are UTC; "now" is Fri 4 Dec 14:32, as in the designs.
@MainActor
enum DesignFixtures {
    static let tz = TimeZone(secondsFromGMT: 0) ?? .gmt
    /// 2026-12-04 14:32 UTC.
    static let now: Int64 = 1_796_394_720
    static func at(_ hh: Int, _ mm: Int) -> Int64 {
        now - (14 * 3600 + 32 * 60) + Int64(hh * 3600 + mm * 60)
    }

    // MARK: m2 sessions

    static var docs: Session {
        Session(
            sid: "0f3c2a10-docs", short: "4f2a", name: "docs", folder: "docs", cwd: "/srv/code/docs",
            state: .needsYou, reason: "question", mission: "update API reference",
            next: "approve the new endpoint table", since: at(14, 20), stale: false, startedAt: at(13, 58),
            terminal: SessionTerminal(label: "iTerm2 · tab 3", program: "iTerm.app"),
            capabilities: SessionCapabilities(jump: "iterm2"),
            pings: SessionPings(
                sent: [PingSentRecord(level: 1, at: at(14, 30), channels: ["desktop", "slack"])],
                next: PingNext(level: 2, due: at(14, 50)),
                steps: [
                    PingStep(level: 1, minutes: 10, due: at(14, 30), channels: ["desktop", "slack"], sentAt: at(14, 30)),
                    PingStep(level: 2, minutes: 30, due: at(14, 50), channels: ["desktop", "slack"]),
                    PingStep(level: 3, minutes: 90, due: at(15, 50), channels: ["desktop", "slack"]),
                ]
            ),
            lastReply: "I've regenerated the endpoint table from openapi.yaml. Two endpoints changed shape, /v2/invoices and /v2/refunds. Should I mark the old ones deprecated, or remove them from the reference?",
            lastReplyAt: at(14, 20),
            question: "deprecate the old endpoints, or remove them?"
        )
    }

    static var billing: Session {
        Session(
            sid: "7a1d9e22-billing", short: "9c1e", name: "billing", folder: "billing", cwd: "/srv/code/billing",
            state: .needsYou, reason: "permission", mission: "upgrade Stripe SDK",
            since: at(14, 29), startedAt: at(13, 40),
            terminal: SessionTerminal(label: "ghostty · tab 2", program: "ghostty", tmuxPane: "%2"),
            capabilities: SessionCapabilities(jump: "tmux"),
            permission: SessionPermission(tool: "Bash", input: "npm run migrate -- --env=staging"),
            lastReply: "The SDK upgrade adds a column to the payments table. I want to run the migration on staging before the test suite.",
            lastReplyAt: at(14, 29)
        )
    }

    static var infra: Session {
        Session(
            sid: "c4b8f031-infra", short: "2b7d", name: "infra", folder: "infra", cwd: "/srv/code/infra",
            state: .blocked, mission: "nightly backup job", next: "needs S3 write access",
            since: at(13, 51), stale: true, startedAt: at(13, 10),
            terminal: SessionTerminal(label: "Terminal · tab 1", program: "Apple_Terminal"),
            capabilities: SessionCapabilities(jump: "terminal"),
            pings: SessionPings(
                sent: [
                    PingSentRecord(level: 1, at: at(14, 1), channels: ["desktop"]),
                    PingSentRecord(level: 2, at: at(14, 21), channels: ["desktop"]),
                ],
                steps: []
            )
        )
    }

    static func simple(_ folder: String, _ state: SessionState, _ mission: String, since: Int64, stale: Bool = false) -> Session {
        Session(
            sid: "\(folder)-sid", short: nil, name: folder, folder: folder, cwd: "/srv/code/\(folder)",
            state: state, mission: mission, since: since, stale: stale, startedAt: since
        )
    }

    static var m2Sessions: [Session] {
        [
            docs, billing, infra,
            simple("web-app", .done, "fix login redirect", since: at(14, 12), stale: true),
            simple("site", .done, "pricing page copy", since: at(13, 27), stale: true),
            simple("data-pipeline", .idle, "null date parsing", since: at(13, 44), stale: true),
            simple("api", .working, "flaky reconnect test", since: at(14, 26)),
            simple("mobile", .working, "offline sync queue", since: at(14, 30)),
        ]
    }

    static var macAndSlack: [ChannelRow] {
        [ChannelRow(id: "desktop", label: "Mac", on: true), ChannelRow(id: "slack", label: "Slack", on: true)]
    }

    static var m2Signals: Signals {
        Signals(
            sentToday: 3, dailyMax: 20, channels: macAndSlack,
            scheduled: [
                ScheduledRow(at: at(14, 50), sid: docs.sid, folder: "docs", kind: "ping", level: 2, minutes: 30, why: ""),
                ScheduledRow(at: at(14, 39), sid: billing.sid, folder: "billing", kind: "ping", level: 1, minutes: 10, why: ""),
            ]
        )
    }

    static func model(
        _ snapshot: Snapshot,
        now: Int64 = DesignFixtures.now,
        agentReachable: Bool = true,
        client: (any AgentTransport)? = nil,
        pasteboard: FakePasteboard = FakePasteboard(),
        system: FakeSystem = FakeSystem()
    ) -> AppModel {
        AppModel(
            client: client, pasteboard: pasteboard, system: system, snapshot: snapshot,
            now: now, agentReachable: agentReachable, timeZone: tz, clock: { now }
        )
    }

    static func m2Model() -> AppModel {
        model(Snapshot(sessions: m2Sessions, signals: m2Signals, problems: []))
    }

    // MARK: m3

    static func m3aModel() -> AppModel {
        let m = m2Model()
        m.route = .detail(sid: docs.sid)
        m.detailHistory = [
            HistorySegment(state: "working", from: at(13, 58), to: at(14, 20)),
            HistorySegment(state: "needs-you", from: at(14, 20)),
        ]
        return m
    }

    static func m3bModel() -> AppModel {
        let m = m2Model()
        m.route = .detail(sid: billing.sid)
        return m
    }

    // MARK: m4 logbook

    static func entry(
        _ folder: String, _ mission: String, _ from: (Int, Int), _ to: (Int, Int), state: String,
        summary: LogbookSummary? = nil, model: String? = nil
    ) -> LogbookEntry {
        LogbookEntry(
            sid: "\(folder)-log", folder: folder, cwd: "/srv/code/\(folder)", mission: mission, state: state,
            startedAt: at(from.0, from.1), endedAt: at(to.0, to.1),
            resumeCmd: "cd '/srv/code/\(folder)' && claude -r \(folder)-log", summary: summary, summaryModel: model
        )
    }

    static var m4Entries: [LogbookEntry] {
        [
            entry("api", "fix flaky test", (9, 5), (10, 40), state: "done",
                  summary: LogbookSummary(
                      goal: "make the reconnect test stop failing on CI",
                      done: "found a race in the retry timer, added a fake clock",
                      next: "open the PR", blocked: "nothing"
                  ),
                  model: "Haiku"),
            entry("infra", "terraform plan for staging", (9, 20), (11, 10), state: "done"),
            entry("web-dashboard", "login redirect loop", (10, 15), (12, 2), state: "needs-you"),
            entry("docs-site", "changelog for 0.3", (11, 30), (13, 27), state: "done"),
            entry("mobile", "push token refresh", (12, 10), (13, 30), state: "blocked"),
            entry("billing", "stripe webhook retries", (13, 15), (14, 26), state: "done"),
        ]
    }

    /// 21 Nov to 4 Dec, as the `m4` bars.
    static var m4Days: [LogbookDayCount] {
        let counts = [0, 0, 4, 6, 3, 7, 5, 0, 1, 6, 8, 5, 7, 6]
        return counts.enumerated().map { i, c in
            LogbookDayCount(date: Format.shiftDay(dateString: "2026-12-04", byDays: i - 13, timeZone: tz), entries: c, done: c, open: 0)
        }
    }

    static func m4Model() -> AppModel {
        let m = m2Model()
        m.route = .logbook
        m.logbookEntries = m4Entries
        m.logbookDays14 = m4Days
        m.selectedLogbookID = m4Entries[0].id
        m.canResumeInNewTab = true
        m.todayClosedCount = 6
        return m
    }

    // MARK: m5 edge states

    static func m5NothingRunning() -> AppModel {
        let m = model(Snapshot(sessions: [], signals: Signals(channels: macAndSlack), problems: []))
        m.todayClosedCount = 6
        return m
    }

    /// The three waiting sessions of the `m5` panels, `since` relative to `now`.
    static func m5Waiting(now: Int64) -> [Session] {
        [
            Session(sid: docs.sid, short: docs.short, name: "docs", folder: "docs", cwd: docs.cwd, state: .needsYou,
                    reason: "question", mission: "update API reference", since: now - 12 * 60,
                    capabilities: SessionCapabilities(jump: "iterm2"), question: "deprecate the old endpoints, or remove them?"),
            Session(sid: billing.sid, short: billing.short, name: "billing", folder: "billing", cwd: billing.cwd, state: .needsYou,
                    reason: "permission", mission: "upgrade Stripe SDK", since: now - 3 * 60,
                    capabilities: SessionCapabilities(jump: "tmux"), permission: billing.permission),
            Session(sid: infra.sid, short: infra.short, name: "infra", folder: "infra", cwd: infra.cwd, state: .blocked,
                    mission: "nightly backup job", next: "needs S3 write access", since: now - 41 * 60, stale: true,
                    capabilities: SessionCapabilities(jump: "terminal")),
        ]
    }

    /// "Paused until 15:32 · No pings for the next 58m".
    static func m5Paused() -> AppModel {
        let t = at(14, 34)
        return model(
            Snapshot(sessions: m5Waiting(now: t), signals: Signals(pausedUntil: at(15, 32), sentToday: 4, dailyMax: 20, channels: macAndSlack), problems: []),
            now: t
        )
    }

    /// "After 20 pings today · Daily limit reached".
    static func m5DailyLimit() -> AppModel {
        let t = at(14, 34)
        return model(
            Snapshot(sessions: m5Waiting(now: t), signals: Signals(sentToday: 20, dailyMax: 20, channels: macAndSlack), problems: []),
            now: t
        )
    }

    /// "Quiet until 08:00", at 23:10 with docs waiting 40m and api working 1h 2m.
    static func m5Quiet() -> AppModel {
        let t = at(23, 10)
        let quietEnd = at(23, 10) + (8 * 60 + 50) * 60
        let waiting = Session(
            sid: docs.sid, short: docs.short, name: "docs", folder: "docs", cwd: docs.cwd, state: .needsYou,
            reason: "question", mission: "update API reference", since: t - 40 * 60, stale: true,
            capabilities: SessionCapabilities(jump: "iterm2"), question: "deprecate the old endpoints, or remove them?"
        )
        let working = simple("api", .working, "nightly test run", since: t - 62 * 60)
        return model(
            Snapshot(
                sessions: [waiting, working],
                signals: Signals(
                    quietUntil: quietEnd, sentToday: 5, dailyMax: 20, channels: macAndSlack,
                    quietCatchup: [QuietCatchupRow(at: quietEnd, sid: docs.sid, folder: "docs")]
                ),
                problems: []
            ),
            now: t
        )
    }

    static var cannotList: Problem {
        Problem(
            id: "claude_cannot_list", severity: "error", title: "Claude Code can't list sessions",
            detail: "Update Claude Code, then open this menu again.", fixCommand: "claude update", action: "copy"
        )
    }

    static var beforeInstall: Problem {
        Problem(
            id: "sessions_before_install", severity: "info", title: "2 sessions started before install",
            detail: "They show up fully after a restart, or resume them with claude -r.", action: "doctor"
        )
    }

    static var slackRejected: Problem {
        Problem(
            id: "slack_rejected", severity: "warn", title: "Slack didn't accept the last message",
            detail: "The link may have been removed.", action: "slack_setup"
        )
    }

    /// `m5` needs fixing: one error card and two grey `i` cards.
    static func m5NeedsFixing() -> AppModel {
        model(Snapshot(sessions: [], signals: Signals(channels: macAndSlack), problems: [cannotList, beforeInstall, slackRejected]))
    }

    /// Agent down with the last list still in memory: none of it may show (rule 3).
    static func agentDown() -> AppModel {
        model(Snapshot(sessions: m2Sessions, signals: m2Signals, problems: []), agentReachable: false)
    }
}

// MARK: Test doubles

@MainActor
final class FakePasteboard: Pasteboard {
    var copied: [String] = []
    func copy(_ text: String) { copied.append(text) }
}

@MainActor
final class FakeSystem: SystemActions {
    var opened: [URL] = []
    var revealed: [String] = []
    var terminals: [String?] = []
    var openFileResult = true
    var terminalResult = true

    func openFile(_ url: URL) -> Bool {
        opened.append(url)
        return openFileResult
    }

    func revealInFinder(_ path: String) { revealed.append(path) }

    func openTerminal(program: String?) -> Bool {
        terminals.append(program)
        return terminalResult
    }
}

/// An agent that answers from canned values and records every call. No socket.
final class FakeTransport: AgentTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var _calls: [String] = []
    var calls: [String] { lock.withLock { _calls } }
    private func record(_ s: String) { lock.withLock { _calls.append(s) } }

    var snapshotResult: Result<Snapshot, AgentClientError> = .success(.empty)
    var jumpResult: Result<JumpResponse, AgentClientError> = .success(JumpResponse(ok: true, method: "iterm2", app: "iTerm2", front: true, command: nil, copied: nil, error: nil))
    var openTabResult: Result<OpenTabResponse, AgentClientError> = .success(OpenTabResponse(ok: true, method: "iterm2", error: nil))
    var notifyResult: [String: AgentClientError] = [:]
    var pauseError: AgentClientError?
    var muteError: AgentClientError?
    var logbookEntries: [LogbookEntry] = []
    var logbookDays: [LogbookDayCount] = []
    var logbookPathResult: (path: String, exists: Bool) = ("/srv/logbook/2026-12-04.md", true)
    var configValues: [String: String] = [:]
    var resume = "cd '/srv/code/docs' && claude -r sid"

    func snapshot() async throws -> Snapshot { record("snapshot"); return try snapshotResult.get() }
    func refresh() async throws { record("refresh") }
    func jump(sid: String) async throws -> JumpResponse { record("jump \(sid)"); return try jumpResult.get() }
    func openInNewTab(sid: String, check: Bool) async throws -> OpenTabResponse {
        record("open_in_new_tab \(sid) check=\(check)")
        return try openTabResult.get()
    }
    func attachCommand(sid: String) async throws -> String { record("attach_command \(sid)"); return "claude attach x" }
    func resumeCommand(sid: String) async throws -> String { record("resume_command \(sid)"); return resume }
    func mute(sid: String, on: Bool) async throws {
        record("mute \(sid) \(on)")
        if let muteError { throw muteError }
    }
    func pause(minutes: Int) async throws -> Int64? {
        record("pause \(minutes)")
        if let pauseError { throw pauseError }
        return nil
    }
    func resume() async throws { record("resume") }
    func notifyNow(sid: String) async throws {
        record("notify_now \(sid)")
        if let e = notifyResult[sid] { throw e }
    }
    func logbook(date: String) async throws -> [LogbookEntry] { record("logbook \(date)"); return logbookEntries }
    func logbookRange(from: String, to: String) async throws -> [LogbookDayCount] { record("logbook_range \(from) \(to)"); return logbookDays }
    func logbookSearch(query: String, days: Int) async throws -> [LogbookEntry] { record("logbook_search \(query) \(days)"); return logbookEntries }
    func logbookPath(date: String) async throws -> (path: String, exists: Bool) { record("logbook_path \(date)"); return logbookPathResult }
    func history(sid: String) async throws -> [HistorySegment] { record("history \(sid)"); return [] }
    func transcriptTail(sid: String, turns: Int) async throws -> [TranscriptTurn] { [] }
    func doctor() async throws -> [DoctorCheck] { record("doctor"); return [] }
    func configGet(key: String) async throws -> String {
        record("config_get \(key)")
        guard let v = configValues[key] else { throw AgentClientError.serverError(code: "unknown_key", message: nil) }
        return v
    }
    func ack(notificationID: String) async throws -> Bool { record("ack \(notificationID)"); return false }
    func configList() async throws -> [SettingItem] { record("config_list"); return [] }
    func configSet(key: String, value: String) async throws -> String { record("config_set \(key) \(value)"); return value }
    func configReset(key: String) async throws -> String { record("config_reset \(key)"); return "" }
    func rulesGet() async throws -> [FolderRule] { record("rules_get"); return [] }
    func rulesSet(rules: [FolderRule]) async throws { record("rules_set") }
    func testNotify(channel: String) async throws { record("test_notify \(channel)") }
    func dataStats() async throws -> DataStats { record("data_stats"); return DataStats(folders: [], totalBytes: 0) }
    func startSubscription(onEvent: @escaping @Sendable (AgentEvent) -> Void) {}
    func stopSubscription() {}
}
