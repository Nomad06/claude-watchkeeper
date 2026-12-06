import Foundation

@MainActor
public enum SnapshotFixtures {
    public static let fixedNow: Int64 = 1_760_000_000
    public static let fixedTimeZone: TimeZone = TimeZone(secondsFromGMT: 0) ?? .gmt

    public static func makeSessionsModel() -> AppModel {
        let s1 = Session(
            sid: "sess-api-01",
            short: "s1",
            name: "sess-api-01",
            folder: "payments-api",
            cwd: "/workspace/payments-api",
            group: 1,
            state: .needsYou,
            reason: "Waiting on your answer",
            mission: "Migrate webhook verification to Ed25519",
            since: fixedNow - 18 * 60,
            stale: true,
            muted: false,
            startedAt: fixedNow - 45 * 60,
            terminal: SessionTerminal(label: "iTerm · %4", program: "iTerm.app", tmuxPane: "%4"),
            capabilities: SessionCapabilities(jump: "iterm2+tmux", reply: false, answer: false),
            question: "Should old HMAC secrets remain accepted during the 7-day rollout?"
        )

        let s2 = Session(
            sid: "sess-ui-02",
            short: "s2",
            name: "sess-ui-02",
            folder: "web-dashboard",
            cwd: "/workspace/web-dashboard",
            group: 1,
            state: .blocked,
            reason: "Permission needed for Bash",
            mission: "Run Playwright visual regression suite",
            since: fixedNow - 6 * 60,
            stale: false,
            muted: false,
            startedAt: fixedNow - 22 * 60,
            terminal: SessionTerminal(label: "tmux %7", program: "WezTerm", tmuxPane: "%7"),
            capabilities: SessionCapabilities(jump: "tmux", reply: false, answer: false),
            permission: SessionPermission(
                tool: "Bash",
                input: "npx playwright test tests/checkout.spec.ts --update-snapshots",
                alwaysRule: "Bash(npx playwright test:*)"
            )
        )

        let s3 = Session(
            sid: "sess-docs-03",
            short: "s3",
            name: "sess-docs-03",
            folder: "docs",
            cwd: "/workspace/docs",
            group: 2,
            state: .done,
            reason: "Finished updating API reference",
            mission: "Update authentication API reference examples",
            since: fixedNow - 12 * 60,
            stale: false,
            muted: true,
            startedAt: fixedNow - 38 * 60,
            terminal: SessionTerminal(label: "Terminal", program: "Terminal"),
            capabilities: SessionCapabilities(jump: nil, reply: false, answer: false)
        )

        let s4 = Session(
            sid: "sess-core-04",
            short: "s4",
            name: "sess-core-04",
            folder: "wk-core",
            cwd: "/workspace/wk-core",
            group: 4,
            state: .working,
            reason: "Running cargo test",
            mission: "Add retry jitter for webhook delivery",
            since: fixedNow - 40,
            stale: false,
            muted: false,
            startedAt: fixedNow - 9 * 60,
            terminal: SessionTerminal(label: "kitty", program: "kitty"),
            capabilities: SessionCapabilities(jump: "kitty", reply: false, answer: false)
        )

        let signals = Signals(
            pausedUntil: nil,
            quietUntil: nil,
            sentToday: 3,
            dailyMax: 20,
            channels: [
                ChannelRow(id: "desktop", label: "Mac", on: true),
                ChannelRow(id: "slack", label: "Slack", on: true),
            ]
        )

        let model = AppModel(
            snapshot: Snapshot(sessions: [s1, s2, s3, s4], signals: signals, problems: [], truncated: false),
            now: fixedNow,
            agentReachable: true,
            timeZone: fixedTimeZone
        )
        model.todayClosedCount = 2
        model.selectedSessionID = s1.sid
        return model
    }

    public static func makeDetailModel() -> AppModel {
        let model = makeSessionsModel()
        let sid = "sess-api-01"
        model.route = .detail(sid: sid)
        model.detailHistory = [
            HistorySegment(state: "working", from: fixedNow - 45 * 60, to: fixedNow - 30 * 60),
            HistorySegment(state: "idle", from: fixedNow - 30 * 60, to: fixedNow - 24 * 60),
            HistorySegment(state: "working", from: fixedNow - 24 * 60, to: fixedNow - 18 * 60),
            HistorySegment(state: "needs-you", from: fixedNow - 18 * 60, to: nil),
        ]
        if let first = model.snapshot.sessions.first {
            let enriched = Session(
                sid: first.sid,
                short: first.short,
                name: first.name,
                folder: first.folder,
                cwd: first.cwd,
                group: first.group,
                state: first.state,
                reason: first.reason,
                mission: first.mission,
                next: "Roll out Ed25519 key rotation script",
                since: first.since,
                stale: first.stale,
                muted: first.muted,
                startedAt: first.startedAt,
                terminal: first.terminal,
                capabilities: first.capabilities,
                pings: SessionPings(
                    sent: [
                        PingSentRecord(level: 1, at: fixedNow - 13 * 60, channels: ["desktop"]),
                        PingSentRecord(level: 2, at: fixedNow - 3 * 60, channels: ["desktop", "slack"]),
                    ],
                    next: PingNext(level: 3, due: fixedNow + 12 * 60),
                    steps: []
                ),
                question: first.question
            )
            var sessions = model.snapshot.sessions
            sessions[0] = enriched
            model.snapshot = Snapshot(sessions: sessions, signals: model.snapshot.signals, problems: [])
        }
        model.detailTurns = [
            TranscriptTurn(role: "user", text: "Migrate webhook signature verification to Ed25519.", at: fixedNow - 44 * 60),
            TranscriptTurn(role: "assistant", text: "Implemented Ed25519 verifier and key parser. Ready for rollout confirmation.", at: fixedNow - 18 * 60),
        ]
        return model
    }

    public static func makePermissionModel() -> AppModel {
        let model = makeSessionsModel()
        let sid = "sess-ui-02"
        model.route = .detail(sid: sid)
        model.detailHistory = [
            HistorySegment(state: "working", from: fixedNow - 22 * 60, to: fixedNow - 6 * 60),
            HistorySegment(state: "blocked", from: fixedNow - 6 * 60, to: nil),
        ]
        return model
    }

    public static func makeLogbookModel() -> AppModel {
        let model = makeSessionsModel()
        model.route = .logbook
        let today = Format.dayString(epoch: fixedNow, timeZone: fixedTimeZone)
        model.logbookDate = today
        model.todayClosedCount = 2

        var days: [LogbookDayCount] = []
        let counts = [1, 0, 3, 2, 4, 1, 0, 2, 5, 3, 1, 2, 4, 2]
        for (idx, count) in counts.enumerated() {
            let day = Format.shiftDay(dateString: today, byDays: -(counts.count - 1 - idx), timeZone: fixedTimeZone)
            days.append(LogbookDayCount(date: day, entries: count, done: count, open: 0))
        }
        model.logbookDays14 = days

        let e1 = LogbookEntry(
            sid: "closed-01",
            folder: "billing-service",
            cwd: "/workspace/billing-service",
            mission: "Fix idempotency key collision on invoice retries",
            state: "done",
            reason: "Completed and tests green",
            next: "Open PR against staging and verify webhook replay",
            startedAt: fixedNow - 4 * 3600,
            endedAt: fixedNow - 2 * 3600,
            resumeCmd: "cd '/workspace/billing-service' && claude -r closed-01",
            summary: LogbookSummary(
                goal: "Fix idempotency key collision on invoice retries",
                done: "Ignored in basic mode",
                next: "Open PR against staging and verify webhook replay",
                blocked: nil
            ),
            summaryModel: "basic"
        )
        let e2 = LogbookEntry(
            sid: "closed-02",
            folder: "cli-tools",
            cwd: "/workspace/cli-tools",
            mission: "Clean up stale lockfile handling",
            state: "done",
            startedAt: fixedNow - 6 * 3600,
            endedAt: fixedNow - 5 * 3600,
            resumeCmd: "cd '/workspace/cli-tools' && claude -r closed-02"
        )
        model.logbookEntries = [e1, e2]
        model.selectedLogbookSID = e1.sid
        model.canResumeInNewTab = true
        return model
    }

    public static func makeEmptyModel() -> AppModel {
        AppModel(
            snapshot: .empty,
            now: fixedNow,
            agentReachable: true,
            timeZone: fixedTimeZone
        )
    }

    public static func makeProblemModel() -> AppModel {
        let model = makeEmptyModel()
        model.snapshot = Snapshot(
            sessions: [],
            signals: .empty,
            problems: [
                Problem(
                    id: "hook",
                    severity: "error",
                    title: "Claude Code hook not installed",
                    detail: "Missing watchkeeper hook in ~/.claude/settings.json",
                    fixCommand: "watchkeeper doctor --fix"
                ),
            ]
        )
        return model
    }

    public static func makePausedModel() -> AppModel {
        let model = makeSessionsModel()
        let pausedSignals = Signals(
            pausedUntil: fixedNow + 45 * 60,
            quietUntil: nil,
            sentToday: 3,
            dailyMax: 20,
            channels: model.snapshot.signals.channels
        )
        model.snapshot = Snapshot(
            sessions: model.snapshot.sessions,
            signals: pausedSignals,
            problems: []
        )
        return model
    }

    public static func makeSettingsFixture() -> (appModel: AppModel, settings: SettingsModel) {
        let appModel = makeSessionsModel()
        let settings = SettingsModel(client: nil, appModel: appModel)
        let loadedSettings: [SettingItem] = [
            SettingItem(key: "notify", value: "desktop,slack", default: "desktop", group: "notifications", description: "", changed: true),
            SettingItem(key: "notify_sound", value: "Glass", default: "Glass", group: "notifications", description: "", changed: false),
            SettingItem(key: "native_notifications", value: "auto", default: "auto", group: "notifications", description: "", changed: false),
            SettingItem(key: "notify_on", value: "question,permission,blocked", default: "question,permission,blocked", group: "notifications", description: "", changed: false),
            SettingItem(key: "notify_done", value: "0", default: "0", group: "notifications", description: "", changed: false),
            SettingItem(key: "quiet_hours", value: "22-8", default: "", group: "notifications", description: "", changed: true),
            SettingItem(key: "quiet_all_day", value: "sat,sun", default: "", group: "notifications", description: "", changed: true),
            SettingItem(key: "notify_steps", value: "10:desktop,30:desktop+slack,90:desktop+slack+focus", default: "10:desktop,30:desktop,90:desktop", group: "notifications", description: "", changed: true),
            SettingItem(key: "notify_daily_max", value: "20", default: "20", group: "notifications", description: "", changed: false),
            SettingItem(key: "notify_detail", value: "mission", default: "mission", group: "notifications", description: "", changed: false),
            SettingItem(key: "stale_minutes", value: "15", default: "15", group: "general", description: "", changed: false),
            SettingItem(key: "enforce_footer", value: "0", default: "0", group: "general", description: "", changed: false),
            SettingItem(key: "logbook_after", value: "60", default: "60", group: "logbook", description: "", changed: false),
            SettingItem(key: "logbook_days", value: "30", default: "30", group: "logbook", description: "", changed: false),
            SettingItem(key: "logbook_summary", value: "basic", default: "basic", group: "logbook", description: "", changed: false),
        ]
        let rules = [
            FolderRule(folder: "infra", when: "now", channels: ["desktop", "slack"]),
            FolderRule(folder: "site", when: "never", channels: []),
        ]
        let stats = DataStats(
            folders: [
                DataFolderStat(name: "logs", files: 12, bytes: 148_000),
                DataFolderStat(name: "logbook", files: 9, bytes: 94_000),
            ],
            totalBytes: 242_000
        )
        let signals = Signals(
            pausedUntil: nil,
            quietUntil: nil,
            sentToday: 7,
            dailyMax: 20,
            channels: [
                ChannelRow(id: "desktop", label: "Mac", on: true),
                ChannelRow(id: "slack", label: "Slack", on: true),
            ],
            slack: SlackInfo(mode: "webhook", connected: true, storedIn: "config", channelName: "#claude-pings"),
            scheduled: []
        )
        appModel.snapshot = Snapshot(
            sessions: appModel.snapshot.sessions,
            signals: signals,
            problems: []
        )
        settings.apply(loadedSettings: loadedSettings, loadedRules: rules, stats: stats)
        return (appModel, settings)
    }
}
