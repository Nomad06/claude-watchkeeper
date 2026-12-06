import AppKit
import Foundation
import XCTest
@testable import WatchkeeperCore

private final class MockSettingsTransport: AgentTransport, @unchecked Sendable {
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
        FolderRule(folder: "site", when: "never", channels: []),
    ]
    var lastTestChannel: String?
    var setCalls: [(String, String)] = []

    func snapshot() async throws -> Snapshot { .empty }
    func refresh() async throws {}
    func jump(sid: String) async throws -> JumpResponse {
        JumpResponse(ok: true, method: "mock", app: nil, front: true, command: nil, copied: false, error: nil)
    }
    func openInNewTab(sid: String, check: Bool) async throws -> OpenTabResponse {
        OpenTabResponse(ok: true, method: "mock", error: nil)
    }
    func reply(sid: String, text: String, via: String) async throws -> String { "tmux" }
    func answer(sid: String, choice: String, reason: String?, via: String) async throws -> String { "tmux" }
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
    func ack(notificationID: String) async throws {}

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
        lock.withLock {
            values[key] = value
            setCalls.append((key, value))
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
    func testBannerCategoriesMatchDefaultAndOptInVariants() {
        let forbiddenWhenDisabled = Set(["Reply", "Allow once", "Always allow", "Deny"])
        for cat in [BannerCategoryID.session, .permission, .finished, .info] {
            for (_, title) in cat.actions {
                XCTAssertFalse(
                    forbiddenWhenDisabled.contains(title),
                    "Default category \(cat.rawValue) must not expose action '\(title)'"
                )
            }
        }
        XCTAssertEqual(BannerCategoryID.session.actions.map(\.id), [.jump, .mute])
        XCTAssertEqual(BannerCategoryID.permission.actions.map(\.id), [.show])
        XCTAssertEqual(BannerCategoryID.finished.actions.map(\.id), [.jump, .logbook])
        XCTAssertTrue(BannerCategoryID.info.actions.isEmpty)

        XCTAssertEqual(BannerCategoryID.sessionReply.actions.map(\.id), [.reply, .jump, .mute])
        XCTAssertEqual(BannerCategoryID.permissionAnswer.actions.map(\.id), [.allowOnce, .deny, .show])
    }

    func testBannerContentSpecCoversAllN2Variants() {
        let needsYou = BannerPayload(
            id: "n-1",
            thread: "sid-1",
            sid: "sid-1",
            title: "docs needs you",
            subtitle: "update\u{0007} API reference",
            body: "Waiting 10m · Next: approve the new endpoint table",
            category: "WK_SESSION",
            sound: "Glass",
            level: "time-sensitive",
            state: "needs-you",
            kind: "needs-you",
            wait: 600,
            folder: "docs"
        )
        let lightSpec = BannerContentSpec.from(payload: needsYou, isDark: false)
        XCTAssertEqual(lightSpec.subtitle, "update  API reference")
        XCTAssertEqual(lightSpec.category, .session)
        XCTAssertEqual(lightSpec.soundName, "Glass")
        XCTAssertEqual(lightSpec.tileKind, .needsYou)
        XCTAssertTrue(lightSpec.requestedTimeSensitive)

        let darkSpec = BannerContentSpec.from(payload: needsYou, isDark: true)
        XCTAssertEqual(darkSpec.tileKind, .needsYouDark)

        let blocked = BannerPayload(
            id: "n-2",
            thread: "sid-2",
            sid: "sid-2",
            title: "billing blocked",
            subtitle: "stripe webhook migration",
            body: "Waiting 15m · Command timed out waiting for confirmation",
            category: "WK_PERMISSION",
            sound: "Ping",
            level: "time-sensitive",
            state: "blocked",
            kind: "blocked",
            wait: 900,
            folder: "billing"
        )
        let blockedSpec = BannerContentSpec.from(payload: blocked)
        XCTAssertEqual(blockedSpec.category, .permission)
        XCTAssertEqual(blockedSpec.tileKind, .blocked)
        XCTAssertEqual(blockedSpec.soundName, "Ping")

        let done = BannerPayload(
            id: "n-3",
            thread: "sid-3",
            sid: "sid-3",
            title: "auth finished",
            subtitle: "add refresh token rotation",
            body: "Done in 18m · 4 files updated",
            category: "WK_FINISHED",
            sound: "none",
            level: "active",
            state: "done",
            kind: "done",
            wait: 0,
            folder: "auth"
        )
        let doneSpec = BannerContentSpec.from(payload: done)
        XCTAssertEqual(doneSpec.category, .finished)
        XCTAssertEqual(doneSpec.tileKind, .done)
        XCTAssertNil(doneSpec.soundName)
        XCTAssertFalse(doneSpec.requestedTimeSensitive)

        let several = BannerPayload(
            id: "n-4",
            thread: "several",
            sid: nil,
            title: "3 sessions waiting",
            subtitle: nil,
            body: "docs (12m), billing (18m), auth (34m)",
            category: "WK_INFO",
            sound: nil,
            level: "active",
            state: "needs-you",
            kind: "several",
            wait: 2040,
            folder: "several"
        )
        let severalSpec = BannerContentSpec.from(payload: several)
        XCTAssertEqual(severalSpec.category, .info)
        XCTAssertNil(severalSpec.tileKind)
        XCTAssertNil(severalSpec.subtitle)
        XCTAssertNil(severalSpec.soundName)
    }

    func testStateTileRendererProduces68PxPNGsForAllKinds() throws {
        for kind in StateTileKind.allCases {
            let data = try XCTUnwrap(StateTileRenderer.renderPNGData(kind: kind), "Expected PNG data for \(kind)")
            let rep = try XCTUnwrap(NSBitmapImageRep(data: data), "Expected valid NSBitmapImageRep for \(kind)")
            XCTAssertEqual(rep.pixelsWide, 68)
            XCTAssertEqual(rep.pixelsHigh, 68)
        }
        let u1 = try XCTUnwrap(StateTileRenderer.cachedTileURL(kind: .needsYou))
        let u2 = try XCTUnwrap(StateTileRenderer.cachedTileURL(kind: .needsYou))
        XCTAssertEqual(u1, u2)
        XCTAssertTrue(FileManager.default.fileExists(atPath: u1.path))
        let fileData = try Data(contentsOf: u1)
        let fileRep = try XCTUnwrap(NSBitmapImageRep(data: fileData))
        XCTAssertEqual(fileRep.pixelsWide, 68)
        XCTAssertEqual(fileRep.pixelsHigh, 68)
    }

    func testSettingsModelMutationsAndLivePreview() async {
        let transport = MockSettingsTransport()
        let appModel = SnapshotFixtures.makeEmptyModel()
        let model = SettingsModel(client: transport, appModel: appModel)

        await model.loadAll()
        XCTAssertEqual(model.notifySound, "Glass")
        XCTAssertEqual(model.detailMode, "mission")
        XCTAssertEqual(model.steps.map(\.minutes), [10, 30, 90])
        XCTAssertEqual(model.quietDays, ["sat", "sun"])
        XCTAssertEqual(model.rules.count, 2)
        XCTAssertNotNil(model.previewBanner.subtitle)

        // Toggle notify_detail -> minimal updates live preview immediately
        await model.setSetting("notify_detail", "minimal")
        XCTAssertEqual(model.detailMode, "minimal")
        XCTAssertNil(model.previewBanner.subtitle)
        XCTAssertEqual(model.previewBanner.body, "Waiting 10m")

        // Opt-in reply toggle persists and updates SettingsModel
        XCTAssertFalse(model.replyEnabled)
        await model.setSetting("reply", "1")
        XCTAssertTrue(model.replyEnabled)
        XCTAssertEqual(transport.values["reply"], "1")

        let replyBanner = BannerContentSpec.from(payload: BannerPayload(
            id: "n-reply",
            thread: "sid-r",
            sid: "sid-r",
            title: "docs needs you",
            subtitle: nil,
            body: "Waiting 5m",
            category: "WK_SESSION_REPLY",
            sound: nil,
            level: "active",
            state: "needs-you",
            kind: "needs-you",
            wait: 300,
            folder: "docs"
        ), isDark: false)
        XCTAssertEqual(replyBanner.category, .sessionReply)

        let permBanner = BannerContentSpec.from(payload: BannerPayload(
            id: "n-perm",
            thread: "sid-p",
            sid: "sid-p",
            title: "billing wants permission",
            subtitle: nil,
            body: "Bash: npm run migrate",
            category: "WK_PERMISSION_ANSWER",
            sound: nil,
            level: "active",
            state: "needs-you",
            kind: "permission",
            wait: 120,
            folder: "billing"
        ), isDark: false)
        XCTAssertEqual(permBanner.category, .permissionAnswer)

        // Change notify_sound -> updates preview sound
        await model.setSetting("notify_sound", "Submarine")
        let loaded = await (try? transport.configList()) ?? []
        model.apply(loadedSettings: loaded, loadedRules: model.rules)
        XCTAssertEqual(model.notifySound, "Submarine")
        XCTAssertEqual(model.previewBanner.sound, "Submarine")

        // Add & remove reminder step persists encoded notify_steps
        await model.addReminderStep()
        XCTAssertEqual(model.steps.map(\.minutes), [10, 30, 90, 120])
        if let thirdID = model.steps.dropFirst(2).first?.id {
            await model.removeReminderStep(id: thirdID)
        }
        XCTAssertEqual(model.steps.map(\.minutes), [10, 30, 120])
        XCTAssertEqual(transport.values["notify_steps"], "10:desktop,30:desktop+slack,120:desktop+slack")

        // Toggle quiet_all_day
        await model.toggleQuietDay("fri")
        XCTAssertEqual(transport.values["quiet_all_day"], "fri,sat,sun")

        // Save folder rules
        let updatedRules = [FolderRule(folder: "api", when: "quiet", channels: ["desktop"])]
        await model.saveRules(updatedRules)
        XCTAssertEqual(model.rules, updatedRules)
    }
}
