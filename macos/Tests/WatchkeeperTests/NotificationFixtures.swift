import Foundation
@testable import WatchkeeperCore

/// The design's sample data for n1 and n2. It lives only here (CLAUDE.md
/// rule 2). The n2 banners come from the agent's composer:
/// `Fixtures/n2-banners.json` is written by the Rust test
/// `notify::tests::n2_fixture_is_the_composer_output`.
enum NotificationFixtures {
    struct Card: Decodable {
        let card: String
        let banner: BannerPayload
        let linuxBody: String

        enum CodingKeys: String, CodingKey {
            case card, banner
            case linuxBody = "linux_body"
        }
    }

    static var n2URL: URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures/n2-banners.json")
    }

    static func n2Cards() throws -> [Card] {
        try JSONDecoder().decode([Card].self, from: Data(contentsOf: n2URL))
    }

    static func n2Card(_ name: String) throws -> Card {
        guard let card = try n2Cards().first(where: { $0.card == name }) else {
            throw NSError(domain: "NotificationFixtures", code: 1, userInfo: [NSLocalizedDescriptionKey: "no card \(name)"])
        }
        return card
    }

    /// 14:30 UTC, the n1 Slack preview's time.
    static let n1Now: Int64 = 1_764_858_600

    static let n1Settings: [SettingItem] = [
        SettingItem(key: "notify", value: "desktop,slack", default: "desktop", group: "notifications", description: "", changed: true),
        SettingItem(key: "notify_sound", value: "Glass", default: "Glass", group: "notifications", description: "", changed: false),
        SettingItem(key: "native_notifications", value: "auto", default: "auto", group: "notifications", description: "", changed: false),
        SettingItem(key: "notify_on", value: "question,permission,blocked", default: "question,permission,blocked", group: "notifications", description: "", changed: false),
        SettingItem(key: "notify_done", value: "0", default: "0", group: "notifications", description: "", changed: false),
        SettingItem(key: "quiet_hours", value: "22-8", default: "", group: "notifications", description: "", changed: true),
        SettingItem(key: "quiet_all_day", value: "sat,sun", default: "", group: "notifications", description: "", changed: true),
        SettingItem(key: "notify_steps", value: "10:desktop,30:desktop+slack,90:desktop+slack+focus", default: "", group: "notifications", description: "", changed: true),
        SettingItem(key: "notify_daily_max", value: "20", default: "20", group: "notifications", description: "", changed: false),
        SettingItem(key: "notify_detail", value: "mission", default: "mission", group: "notifications", description: "", changed: false),
        SettingItem(key: "stale_minutes", value: "15", default: "15", group: "general", description: "", changed: false),
        SettingItem(key: "enforce_footer", value: "0", default: "0", group: "general", description: "", changed: false),
        SettingItem(key: "logbook_after", value: "60", default: "60", group: "logbook", description: "", changed: false),
        SettingItem(key: "logbook_days", value: "30", default: "30", group: "logbook", description: "", changed: false),
        SettingItem(key: "logbook_summary", value: "basic", default: "basic", group: "logbook", description: "", changed: false),
    ]

    /// The spec's example rules (settings.md §3): `infra now desktop,slack`
    /// and `site never`, as `rules_get` sends them.
    static let n1RulesJSON = """
    {"id":1,"ok":true,"rules":[{"folder":"infra","when":"now","channels":["desktop","slack"]},{"folder":"site","when":"never","channels":null}]}
    """

    static func n1Signals() -> Signals {
        Signals(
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
    }

    /// The waiting session the n1 preview shows.
    static func docsSession(now: Int64) -> Session {
        Session(
            sid: "s-docs",
            short: "d1",
            name: "docs",
            folder: "docs",
            cwd: "/work/docs",
            state: .needsYou,
            mission: "update API reference",
            next: "approve the new endpoint table",
            since: now - 600,
            capabilities: SessionCapabilities(jump: "tmux")
        )
    }

    @MainActor
    static func makeSettingsFixture() throws -> (appModel: AppModel, settings: SettingsModel) {
        let appModel = AppModel(
            pasteboard: FakePasteboard(),
            system: FakeSystem(),
            snapshot: Snapshot(sessions: [docsSession(now: n1Now)], signals: n1Signals(), problems: []),
            now: n1Now,
            agentReachable: true,
            timeZone: TimeZone(secondsFromGMT: 0) ?? .gmt
        )
        let settings = SettingsModel(client: nil, appModel: appModel)
        let rules = try UnixAgentClient.decodeRules(Data(n1RulesJSON.utf8))
        let stats = DataStats(
            folders: [
                DataFolderStat(name: "logs", files: 12, bytes: 148_000),
                DataFolderStat(name: "logbook", files: 9, bytes: 94_000),
            ],
            totalBytes: 242_000
        )
        settings.apply(loadedSettings: n1Settings, loadedRules: rules, stats: stats)
        return (appModel, settings)
    }
}
