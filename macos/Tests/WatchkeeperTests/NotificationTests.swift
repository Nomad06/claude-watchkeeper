import AppKit
import Foundation
import XCTest
@testable import WatchkeeperCore

final class MockSettingsTransport: AgentTransport, @unchecked Sendable {
    private let lock = NSLock()
    var values: [String: String] = [
        "notify": "desktop,slack",
        "notify_sound": "Glass",
        "native_notifications": "auto",
        "notify_on": "question,permission,blocked",
        "notify_done": "0",
        "quiet_hours": "22-8",
        "quiet_all_day": "sat,sun",
        "notify_steps": "10:desktop,30:desktop+slack,90:desktop+slack+focus",
        "notify_daily_max": "20",
        "notify_detail": "mission",
        "stale_minutes": "15",
        "enforce_footer": "0",
        "logbook_after": "60",
        "logbook_days": "30",
        "logbook_summary": "basic",
    ]
    var rules: [FolderRule] = [
        FolderRule(folder: "infra", when: "now", channels: ["desktop", "slack"]),
        FolderRule(folder: "site", when: "never"),
    ]
    var lastTestChannel: String?
    var setCalls: [(String, String)] = []
    /// Keys the agent refuses, with its words.
    var refuse: [String: String] = [:]

    var snapshotValue: Snapshot = .empty
    func snapshot() async throws -> Snapshot { lock.withLock { snapshotValue } }
    func refresh() async throws {}
    func jump(sid: String) async throws -> JumpResponse {
        JumpResponse(ok: true, method: "mock", app: nil, front: true, command: nil, copied: false, error: nil)
    }
    func openInNewTab(sid: String, check: Bool) async throws -> OpenTabResponse {
        OpenTabResponse(ok: true, method: "mock", error: nil)
    }
    func attachCommand(sid: String) async throws -> String { "claude attach \(sid)" }
    func resumeCommand(sid: String) async throws -> String { "claude -r \(sid)" }
    func mute(sid: String, on: Bool) async throws {}
    func pause(minutes: Int) async throws -> Int64? { nil }
    func resume() async throws {}
    func notifyNow(sid: String) async throws {}
    func logbook(date: String) async throws -> [LogbookEntry] { [] }
    func logbookRange(from: String, to: String) async throws -> [LogbookDayCount] { [] }
    func logbookSearch(query: String, days: Int) async throws -> [LogbookEntry] { [] }
    func logbookPath(date: String) async throws -> (path: String, exists: Bool) { ("/tmp/mock.md", false) }
    func history(sid: String) async throws -> [HistorySegment] { [] }
    func transcriptTail(sid: String, turns: Int) async throws -> [TranscriptTurn] { [] }
    func doctor() async throws -> [DoctorCheck] { [] }
    func ack(notificationID: String) async throws -> Bool { false }
    func configGet(key: String) async throws -> String {
        try lock.withLock {
            guard let v = values[key] else { throw AgentClientError.serverError(code: "unknown_key", message: nil) }
            return v
        }
    }

    func configList() async throws -> [SettingItem] {
        lock.withLock {
            values.keys.sorted().map { k in
                SettingItem(
                    key: k,
                    value: values[k] ?? "",
                    default: "",
                    group: "notifications",
                    description: k,
                    changed: true
                )
            }
        }
    }

    func configSet(key: String, value: String) async throws -> String {
        try lock.withLock {
            setCalls.append((key, value))
            if let words = refuse[key] {
                throw AgentClientError.serverError(code: "invalid", message: words)
            }
            values[key] = value
            return value
        }
    }

    func configReset(key: String) async throws -> String {
        lock.withLock {
            values[key] ?? ""
        }
    }

    func rulesGet() async throws -> [FolderRule] {
        lock.withLock { rules }
    }

    func rulesSet(rules newRules: [FolderRule]) async throws {
        lock.withLock { rules = newRules }
    }

    func testNotify(channel: String) async throws {
        lock.withLock { lastTestChannel = channel }
    }

    func dataStats() async throws -> DataStats {
        DataStats(folders: [], totalBytes: 0)
    }

    func startSubscription(onEvent: @escaping @Sendable (AgentEvent) -> Void) {}
    func stopSubscription() {}
}

@MainActor
final class NotificationTests: XCTestCase {
    private let full = BannerCapability(canJump: true, canAttach: true)

    // MARK: categories and buttons (rule 3)

    func testCategoriesOfferNoPreM9ButtonsAndJumpOnlyWhereItWorks() {
        let forbidden = Set(["Reply", "Allow once", "Always allow", "Deny"])
        for cat in BannerCategoryID.allCases {
            for (_, title) in cat.actions {
                XCTAssertFalse(forbidden.contains(title), "\(cat.rawValue) offers \(title)")
            }
        }
        XCTAssertEqual(BannerCategoryID.session.actions.map(\.id), [.jump, .mute])
        XCTAssertEqual(BannerCategoryID.sessionAttach.actions.map(\.title), ["Copy attach command", "Mute"])
        XCTAssertEqual(BannerCategoryID.sessionMute.actions.map(\.id), [.mute])
        XCTAssertEqual(BannerCategoryID.permission.actions.map(\.id), [.show])
        XCTAssertEqual(BannerCategoryID.finished.actions.map(\.id), [.jump, .logbook])
        XCTAssertEqual(BannerCategoryID.finishedNoJump.actions.map(\.id), [.logbook])
        XCTAssertTrue(BannerCategoryID.info.actions.isEmpty)
    }

    func testCategoryFollowsWhatWorksForTheSession() {
        let jump = BannerCapability(canJump: true, canAttach: false)
        let attach = BannerCapability(canJump: false, canAttach: true)
        let nothing = BannerCapability()
        XCTAssertEqual(BannerCategoryID.resolve("WK_SESSION", jump), .session)
        XCTAssertEqual(BannerCategoryID.resolve("WK_SESSION", attach), .sessionAttach)
        XCTAssertEqual(BannerCategoryID.resolve("WK_SESSION", nothing), .sessionMute)
        XCTAssertEqual(BannerCategoryID.resolve("WK_FINISHED", jump), .finished)
        XCTAssertEqual(BannerCategoryID.resolve("WK_FINISHED", attach), .finishedNoJump)
        XCTAssertEqual(BannerCategoryID.resolve("WK_PERMISSION", nothing), .permission)
        XCTAssertEqual(BannerCategoryID.resolve("WK_INFO", full), .info)
        XCTAssertEqual(BannerCategoryID.resolve("WK_SOMETHING_NEW", full), .info)

        // From the session itself: no jump method and no short id means
        // neither Jump nor Copy attach command. An unknown session: nothing.
        let now = NotificationFixtures.n1Now
        let docs = NotificationFixtures.docsSession(now: now)
        XCTAssertEqual(BannerCapability(session: docs), BannerCapability(canJump: true, canAttach: true))
        let plain = Session(sid: "s-2", name: "api", folder: "api", cwd: "/w/api", state: .needsYou, mission: "")
        XCTAssertEqual(BannerCapability(session: plain), BannerCapability())
        XCTAssertEqual(BannerCapability(session: nil), BannerCapability())
    }

    func testBodyClicksAndButtonsGoWhereTheyWork() {
        let jump = BannerCapability(canJump: true)
        let attach = BannerCapability(canJump: false, canAttach: true)
        XCTAssertEqual(BannerRouter.route(actionID: nil, sid: "s", capability: jump), .jump(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: nil, sid: "s", capability: attach), .detail(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: nil, sid: nil, capability: full), .sessions)
        // A Jump button whose session lost its jump since posting.
        XCTAssertEqual(BannerRouter.route(actionID: "WK_JUMP", sid: "s", capability: attach), .detail(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: "WK_JUMP", sid: "s", capability: jump), .jump(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: "WK_COPY_ATTACH", sid: "s", capability: attach), .copyAttach(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: "WK_COPY_ATTACH", sid: "s", capability: BannerCapability()), .detail(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: "WK_MUTE", sid: "s", capability: BannerCapability()), .mute(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: "WK_SHOW", sid: "s", capability: BannerCapability()), .detail(sid: "s"))
        XCTAssertEqual(BannerRouter.route(actionID: "WK_LOGBOOK", sid: "s", capability: BannerCapability()), .logbook)
        XCTAssertEqual(BannerRouter.route(actionID: "WK_REPLY", sid: "s", capability: full), .none)
    }

    // MARK: n2 banners from the composer

    func testN2CardsMapToSpecTilesSoundsAndButtons() throws {
        let cards = try NotificationFixtures.n2Cards()
        XCTAssertEqual(
            cards.map(\.card),
            ["needs-you", "question", "permission", "blocked", "reminder", "focus", "finished", "minimal", "several"]
        )
        func spec(_ name: String, dark: Bool = false) throws -> BannerContentSpec {
            BannerContentSpec.from(payload: try NotificationFixtures.n2Card(name).banner, isDark: dark, capability: full)
        }
        func buttons(_ name: String) throws -> [String] {
            try spec(name).category.actions.map(\.title)
        }
        // Permission prompts wait for you: the amber needs-you tile, not red.
        XCTAssertEqual(try spec("permission").tileKind, .needsYou)
        XCTAssertEqual(try spec("needs-you").tileKind, .needsYou)
        XCTAssertEqual(try spec("needs-you", dark: true).tileKind, .needsYouDark)
        XCTAssertEqual(try spec("blocked").tileKind, .blocked)
        XCTAssertEqual(try spec("focus").tileKind, .blocked)
        XCTAssertEqual(try spec("finished").tileKind, .done)
        XCTAssertNil(try spec("several").tileKind)

        XCTAssertEqual(try buttons("needs-you"), ["Jump", "Mute"])
        XCTAssertEqual(try buttons("reminder"), ["Jump", "Mute"])
        XCTAssertEqual(try buttons("permission"), ["Show"])
        XCTAssertEqual(try buttons("finished"), ["Jump", "Logbook"])
        XCTAssertEqual(try buttons("several"), [])

        XCTAssertEqual(try spec("needs-you").soundName, "Glass")
        XCTAssertNil(try spec("reminder").soundName, "reminders are silent")
        XCTAssertNil(try spec("several").soundName)
        XCTAssertTrue(try spec("focus").requestedTimeSensitive)
        XCTAssertEqual(try spec("reminder").body, "Last reminder at 15:50")
        XCTAssertEqual(try spec("permission").subtitle, "npm run migrate -- --env=staging")
        XCTAssertEqual(try spec("several").title, "3 sessions need you")
        XCTAssertEqual(try spec("several").body, "infra 41m · docs 12m · billing 3m")
    }

    func testControlCharactersAreCleaned() {
        let p = BannerPayload(id: "wk.s", thread: "wk.s", sid: "s", title: "docs needs you",
                              subtitle: "update\u{0007} API", body: "b", category: "WK_SESSION", folder: "docs")
        XCTAssertEqual(BannerContentSpec.from(payload: p).subtitle, "update  API")
    }

    // MARK: delivery (no double banners, no lingering banners)

    func testPostsPastTheirDeadlineAreDropped() throws {
        let raw = """
        {"event":"post_notification","post_notification":{"id":"wk.s","thread":"wk.s","sid":"s","title":"t","subtitle":null,"body":"b","category":"WK_SESSION","sound":null,"level":"active","state":"needs-you","kind":"needs-you","wait":600,"folder":"docs","deadline_ms":5000}}
        """
        guard case .postNotification(let banner)? = UnixAgentClient.decodeEvent(Data(raw.utf8)) else {
            return XCTFail("post_notification not decoded")
        }
        XCTAssertEqual(banner.deadlineMs, 5000)
        XCTAssertFalse(banner.isExpired(nowMs: 4999))
        XCTAssertTrue(banner.isExpired(nowMs: 5001))
        let old = BannerPayload(id: "x", thread: "x", title: "t", body: "b", category: "WK_INFO", folder: "f")
        XCTAssertFalse(old.isExpired(nowMs: .max), "no deadline: never late")
    }

    func testWithdrawEventAndLateAck() {
        // IMPLEMENTATION.md §3: the payload sits under the event's own name.
        let raw = #"{"event":"withdraw_notification","withdraw_notification":{"id":"wk.s-1"}}"#
        guard case .withdrawNotification(let id)? = UnixAgentClient.decodeEvent(Data(raw.utf8)) else {
            return XCTFail("withdraw_notification not decoded")
        }
        XCTAssertEqual(id, "wk.s-1")
        XCTAssertNil(UnixAgentClient.decodeEvent(Data(#"{"event":"withdraw_notification","id":"wk.s-1"}"#.utf8)))
        XCTAssertNil(UnixAgentClient.decodeEvent(Data(#"{"event":"post_notification","notification":{"id":"x"}}"#.utf8)))
        // The op's old name (renamed to spec §3's withdraw_notification) is
        // refused; built from two parts so no code names it.
        let oldName = "dismiss" + "_notification"
        XCTAssertNil(UnixAgentClient.decodeEvent(Data(#"{"event":"\#(oldName)","id":"wk.s-1"}"#.utf8)))
        XCTAssertTrue(UnixAgentClient.ackWasLate(Data(#"{"id":3,"ok":true,"late":true}"#.utf8)))
        XCTAssertFalse(UnixAgentClient.ackWasLate(Data(#"{"id":3,"ok":true}"#.utf8)))
    }

    func testBannersOfSessionsThatStoppedWaitingAreStale() {
        let now = NotificationFixtures.n1Now
        let waiting = NotificationFixtures.docsSession(now: now)
        let answered = Session(sid: "s-api", name: "api", folder: "api", cwd: "/w/api", state: .working, mission: "")
        let delivered = [
            DeliveredBanner(id: "wk.s-docs", sid: "s-docs", category: "WK_SESSION"),
            DeliveredBanner(id: "wk.s-api", sid: "s-api", category: "WK_SESSION_ATTACH"),
            DeliveredBanner(id: "wk.s-api-done", sid: "s-api", category: "WK_FINISHED"),
            DeliveredBanner(id: "wk.s-gone", sid: "s-gone", category: "WK_PERMISSION"),
            DeliveredBanner(id: "wk.test", sid: nil, category: "WK_INFO"),
        ]
        XCTAssertEqual(BannerReconciler.stale(delivered: delivered, sessions: [waiting, answered]), ["wk.s-api"])
    }

    // MARK: tiles

    func testTilesAre68PxAndCachedInAVersionedFolder() throws {
        for kind in StateTileKind.allCases {
            let data = try XCTUnwrap(StateTileRenderer.renderPNGData(kind: kind), "\(kind)")
            let rep = try XCTUnwrap(NSBitmapImageRep(data: data))
            XCTAssertEqual(rep.pixelsWide, 68)
            XCTAssertEqual(rep.pixelsHigh, 68)
        }
        XCTAssertTrue(
            StateTileRenderer.defaultCacheDirectory.lastPathComponent.hasSuffix("-d\(StateTileRenderer.drawingVersion)"),
            StateTileRenderer.defaultCacheDirectory.lastPathComponent
        )
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("wk-tiles-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let u1 = try XCTUnwrap(StateTileRenderer.cachedTileURL(kind: .needsYou, in: dir))
        let u2 = try XCTUnwrap(StateTileRenderer.cachedTileURL(kind: .needsYou, in: dir))
        XCTAssertEqual(u1, u2)
        XCTAssertEqual(u1.deletingLastPathComponent().standardizedFileURL, dir.standardizedFileURL)
        let fileRep = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: u1)))
        XCTAssertEqual(fileRep.pixelsWide, 68)
    }

    // MARK: folder rules round trip (`channels` null)

    func testRulesKeepChannelsNullWithoutInventingDefaults() throws {
        let rules = try UnixAgentClient.decodeRules(Data(NotificationFixtures.n1RulesJSON.utf8))
        XCTAssertEqual(rules, [
            FolderRule(folder: "infra", when: "now", channels: ["desktop", "slack"]),
            FolderRule(folder: "site", when: "never", channels: nil),
        ])
        let sent = UnixAgentClient.encodeRules(rules)
        XCTAssertEqual(sent[0]["channels"] as? [String], ["desktop", "slack"])
        XCTAssertNil(sent[1]["channels"], "no channels of its own: left out, not []")
        XCTAssertEqual(sent[1]["when"] as? String, "never")
        let nowRule = UnixAgentClient.encodeRules([FolderRule(folder: "api", when: "now")])
        XCTAssertNil(nowRule[0]["channels"])
    }
}
