import Foundation
import XCTest
@testable import WatchkeeperCore

@MainActor
final class SettingsModelTests: XCTestCase {
    /// SettingsModel holds the AppModel weakly, as the app does; the tests
    /// keep it alive here.
    private var appModels: [AppModel] = []

    private func loaded(
        _ transport: MockSettingsTransport,
        sessions: [Session] = []
    ) async -> (SettingsModel, AppModel) {
        let now = NotificationFixtures.n1Now
        let snap = Snapshot(sessions: sessions, signals: NotificationFixtures.n1Signals(), problems: [])
        transport.snapshotValue = snap
        let appModel = AppModel(
            pasteboard: FakePasteboard(),
            system: FakeSystem(),
            snapshot: snap,
            now: now,
            agentReachable: true,
            timeZone: TimeZone(secondsFromGMT: 0) ?? .gmt
        )
        appModels.append(appModel)
        let model = SettingsModel(client: transport, appModel: appModel)
        await model.loadAll()
        return (model, appModel)
    }

    func testLoadsAndSavesThroughTheAgent() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        XCTAssertEqual(model.notifySound, "Glass")
        XCTAssertEqual(model.steps.map(\.minutes), [10, 30, 90])
        XCTAssertEqual(model.quietDays, ["sat", "sun"])
        XCTAssertEqual(model.rules.count, 2)
        XCTAssertNil(model.rules[1].channels)

        await model.toggleQuietDay("fri")
        XCTAssertEqual(transport.values["quiet_all_day"], "fri,sat,sun")

        let updated = [FolderRule(folder: "api", when: "now")]
        await model.saveRules(updated)
        XCTAssertEqual(model.rules, updated)
        XCTAssertNil(model.fieldErrors["rules"])
    }

    // MARK: preview (from the snapshot, never design sample data)

    func testPreviewShowsAWaitingSessionAndFollowsDetail() async {
        let now = NotificationFixtures.n1Now
        let (model, _) = await loaded(MockSettingsTransport(), sessions: [NotificationFixtures.docsSession(now: now)])
        XCTAssertEqual(model.previewBanner.title, "docs needs you")
        XCTAssertEqual(model.previewBanner.subtitle, "update API reference")
        XCTAssertEqual(model.previewBanner.body, "Waiting 10m · Next: approve the new endpoint table")
        XCTAssertEqual(
            model.slackPreview,
            SlackPreview(
                emoji: "✋",
                folder: "docs",
                tail: " · update API reference — needs you, waiting 10m",
                next: "Next: approve the new endpoint table",
                time: "14:30"
            )
        )

        await model.setSetting("notify_detail", "minimal")
        XCTAssertNil(model.previewBanner.subtitle)
        XCTAssertEqual(model.previewBanner.body, "Waiting 10m")
        XCTAssertEqual(model.slackPreview.tail, " — needs you, waiting 10m")
        XCTAssertNil(model.slackPreview.next)

        await model.setSetting("notify_sound", "Submarine")
        await model.loadAll()
        XCTAssertEqual(model.previewBanner.sound, "Submarine")
    }

    func testPreviewWaitFollowsTheFirstStep() async {
        let now = NotificationFixtures.n1Now
        let transport = MockSettingsTransport()
        transport.values["notify_steps"] = "15:desktop,90:desktop"
        let (model, _) = await loaded(transport, sessions: [NotificationFixtures.docsSession(now: now)])
        XCTAssertEqual(model.previewBanner.body, "Waiting 15m · Next: approve the new endpoint table")
    }

    func testPreviewWithoutAWaitingSessionUsesNeutralWords() async {
        let (model, _) = await loaded(MockSettingsTransport())
        XCTAssertEqual(model.previewBanner.title, "\(SettingsWords.previewFolder) needs you")
        XCTAssertEqual(model.previewBanner.subtitle, SettingsWords.previewMission)
        XCTAssertEqual(model.previewBanner.body, "Waiting 10m · Next: \(SettingsWords.previewNext)")
    }

    // MARK: errors next to the control, and no rejected value stays

    func testRejectedValueShowsAtItsControlAndReverts() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        transport.refuse["notify_daily_max"] = "Use a number between 1 and 200"
        await model.stepDailyMax(by: 1)
        XCTAssertEqual(model.fieldErrors["notify_daily_max"], "Use a number between 1 and 200")
        XCTAssertEqual(model.dailyMax, 20, "the refused 21 does not stay")
        XCTAssertNil(model.validationError, "not a window-wide error")

        transport.refuse = [:]
        await model.stepDailyMax(by: 1)
        XCTAssertNil(model.fieldErrors["notify_daily_max"])
        XCTAssertEqual(model.dailyMax, 21)
    }

    /// Mac and Slack share the `notify` key; a refusal shows under the
    /// toggle that was used, not under the other row.
    func testChannelErrorsShowUnderTheToggleThatWasUsed() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        transport.refuse["notify"] = "Keep Mac or Slack on"
        model.desktopEnabled = false
        await model.saveNotifyChannels(changed: "desktop")
        XCTAssertEqual(model.fieldErrors["notify.desktop"], "Keep Mac or Slack on")
        XCTAssertNil(model.fieldErrors["notify.slack"])
        XCTAssertNil(model.fieldErrors["notify"])
        XCTAssertTrue(model.desktopEnabled, "the refused change does not stay")

        model.slackEnabled.toggle()
        await model.saveNotifyChannels(changed: "slack")
        XCTAssertEqual(model.fieldErrors["notify.slack"], "Keep Mac or Slack on")
        XCTAssertNil(model.fieldErrors["notify.desktop"], "one try, one error")
    }

    func testNoTriggerLeftIsRefusedWithoutSaving() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        transport.values["notify_on"] = "question"
        await model.loadAll()
        model.onQuestion = false
        await model.saveTriggers()
        XCTAssertEqual(model.fieldErrors["notify_on"], SettingsWords.pickTrigger)
        XCTAssertTrue(model.onQuestion, "back to the stored value")
        XCTAssertFalse(transport.setCalls.contains(where: { $0.0 == "notify_on" }))
    }

    // MARK: reminder steps

    func testAStepKeepsAtLeastOneChannel() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        let first = model.steps[0] // 10:desktop
        await model.toggleStepChannel(id: first.id, slack: false)
        XCTAssertEqual(model.fieldErrors["notify_steps"], SettingsWords.stepNeedsChannel)
        XCTAssertTrue(model.steps[0].desktop)
        XCTAssertFalse(transport.setCalls.contains(where: { $0.0 == "notify_steps" }))
        XCTAssertNil(ReminderStepDraft(minutes: 5, desktop: false, slack: false, focus: false).encoded())
    }

    func testADuplicateMinuteIsRefusedNotBumped() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        let second = model.steps[1] // 30
        await model.setStepMinutes(id: second.id, to: 10)
        XCTAssertEqual(model.fieldErrors["notify_steps"], SettingsWords.stepTaken(10))
        XCTAssertEqual(model.steps.map(\.minutes), [10, 30, 90])
        await model.setStepMinutes(id: second.id, to: 601)
        XCTAssertEqual(model.fieldErrors["notify_steps"], SettingsWords.stepMinutesRange)
        XCTAssertFalse(transport.setCalls.contains(where: { $0.0 == "notify_steps" }))

        await model.setStepMinutes(id: second.id, to: 35)
        XCTAssertNil(model.fieldErrors["notify_steps"])
        XCTAssertEqual(transport.values["notify_steps"], "10:desktop,35:desktop+slack,90:desktop+slack+focus")
    }

    func testAddAndRemoveStepsKeepTheStoredFocusFlag() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        await model.addReminderStep()
        XCTAssertEqual(model.steps.map(\.minutes), [10, 30, 90, 120])
        XCTAssertEqual(
            transport.values["notify_steps"],
            "10:desktop,30:desktop+slack,90:desktop+slack+focus,120:desktop+slack"
        )
        await model.removeReminderStep(id: model.steps[1].id)
        XCTAssertEqual(transport.values["notify_steps"], "10:desktop,90:desktop+slack+focus,120:desktop+slack")
    }

    // MARK: folder rules

    func testRulesWithoutChannelsAreDescribedByNotify() async {
        let transport = MockSettingsTransport()
        let (model, _) = await loaded(transport)
        XCTAssertEqual(model.describe(FolderRule(folder: "infra", when: "now", channels: ["desktop", "slack"])),
                       "Ping right away, Mac and Slack")
        XCTAssertEqual(model.describe(FolderRule(folder: "site", when: "never")), "Never ping, menu only")
        // notify=desktop,slack in the mock.
        XCTAssertEqual(model.describe(FolderRule(folder: "api", when: "now")), "Ping right away, Mac and Slack")
        transport.values["notify"] = "slack"
        await model.loadAll()
        XCTAssertEqual(model.describe(FolderRule(folder: "api", when: "now")), "Ping right away, Slack")
        transport.values["notify"] = "none"
        await model.loadAll()
        XCTAssertEqual(model.describe(FolderRule(folder: "api", when: "now")), "Ping right away, but no channel is on")
    }

    // MARK: n1 words

    func testSoundPillEndsWithTheDesignsTriangle() {
        // n1: `Sound: Glass ▾`, one run of text in the pill's text color.
        XCTAssertEqual(SettingsView.soundPill("Glass"), "Sound: Glass ▾")
    }
}
