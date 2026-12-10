import XCTest
@testable import WatchkeeperCore

/// The words, order and controls the panel shows (I1, I4, I8).
@MainActor
final class PresentationTests: XCTestCase {
    typealias F = DesignFixtures

    func testGroupsKeepTheAgentOrderAndDropEmptyGroups() {
        let groups = Presentation.groups(F.m2Sessions, now: F.now)
        XCTAssertEqual(groups.map(\.title), ["Needs you", "Done", "Idle", "Working"])
        XCTAssertEqual(groups[0].rows.map(\.folder), ["docs", "billing", "infra"])
        XCTAssertEqual(Presentation.groups([F.docs], now: F.now).map(\.group), [1])
    }

    func testSubtitleAndNextPing() {
        XCTAssertEqual(Presentation.subtitle(F.m2Sessions, now: F.now), "8 sessions · 3 waiting on you · longest 41m")
        let ping = Presentation.nextPing(F.m2Signals)
        XCTAssertEqual(ping?.folder, "billing")
        XCTAssertEqual(ping.map { Format.clock(epoch: $0.at, timeZone: F.tz) }, "14:39")
    }

    /// I4: the reason is never shown as is.
    func testReasonBecomesTheDesignWords() {
        XCTAssertEqual(Presentation.detailLine(F.docs), .asks("deprecate the old endpoints, or remove them?"))
        XCTAssertEqual(Presentation.detailLine(F.billing), .wantsToRun("npm run migrate -- --env=staging"))
        XCTAssertEqual(Presentation.detailLine(F.infra), .blocked("needs S3 write access"))
        let noQuestion = Session(sid: "q", name: "q", folder: "q", cwd: "/q", state: .needsYou, reason: "question", mission: "m")
        XCTAssertNil(Presentation.detailLine(noQuestion))
        let noPermission = Session(sid: "p", name: "p", folder: "p", cwd: "/p", state: .needsYou, reason: "permission", mission: "m")
        XCTAssertEqual(Presentation.detailLine(noPermission), .permissionUnknown)
        let other = Session(sid: "o", name: "o", folder: "o", cwd: "/o", state: .needsYou, reason: "", mission: "m")
        XCTAssertNil(Presentation.detailLine(other))
        let edit = Session(sid: "e", name: "e", folder: "e", cwd: "/e", state: .needsYou, reason: "permission", mission: "m",
                           permission: SessionPermission(tool: "Edit", input: "src/app.ts"))
        XCTAssertEqual(Presentation.detailLine(edit), .wantsToRun("Edit src/app.ts"))
        XCTAssertEqual(Presentation.nextLine(F.docs), "approve the new endpoint table")
        XCTAssertNil(Presentation.nextLine(F.infra))
    }

    func testAgeTone() {
        let rows = Presentation.groups(F.m2Sessions, now: F.now).flatMap(\.rows)
        let tone = Dictionary(uniqueKeysWithValues: rows.map { ($0.folder, $0.ageTone) })
        XCTAssertEqual(tone["docs"], .accent)
        XCTAssertEqual(tone["infra"], .stale)
        XCTAssertEqual(tone["web-app"], .stale, "stale done ages are orange (spec §1)")
        XCTAssertEqual(tone["api"], .dim)
    }

    /// Rule 3 and native plan Part A item 6: only controls that work now.
    func testRowActionsFollowCapabilities() {
        XCTAssertEqual(Presentation.rowActions(F.docs), [.jump, .more])
        XCTAssertEqual(Presentation.rowActions(F.billing), [.jump, .details])
        XCTAssertEqual(Presentation.rowActions(F.infra), [.jump, .mute(muted: false)])
        let noJump = Session(sid: "n", short: "ab12", name: "n", folder: "n", cwd: "/n", state: .needsYou, reason: "question", mission: "m")
        XCTAssertEqual(Presentation.rowActions(noJump), [.copyAttach, .more])
        let nothing = Session(sid: "z", name: "z", folder: "z", cwd: "/z", state: .needsYou, reason: "question", mission: "m")
        XCTAssertEqual(Presentation.rowActions(nothing), [.more], "no jump and no short: no jump or copy button")
        XCTAssertEqual(Presentation.rowActions(F.m2Sessions[3]), [], "done rows have no buttons")
    }

    func testMoreMenuHidesWhatCantWork() {
        XCTAssertEqual(Presentation.moreActions(F.docs), [.copyAttach, .copyResume, .mute(muted: false), .openFolder])
        let bare = Session(sid: "b", name: "b", folder: "b", cwd: "", state: .needsYou, reason: "question", mission: "m", muted: true)
        XCTAssertEqual(Presentation.moreActions(bare), [.copyResume, .mute(muted: true)], "no short, no cwd")
    }

    func testDetailButtons() {
        let d = Presentation.detail(F.docs, now: F.now, timeZone: F.tz)
        XCTAssertEqual(d.actions, [.jump, .mute(muted: false), .copyAttach, .copyResume])
        XCTAssertEqual(d.chip, "Needs you · 12m")
        XCTAssertEqual(d.cardLabel, "Claude asked · 14:20")
        XCTAssertEqual(d.cardNext, "approve the new endpoint table")
        XCTAssertEqual(d.pingTiles.map(\.title), ["✓ 10m", "30m", "90m"])
        XCTAssertEqual(d.pingTiles.map(\.meta), ["14:30 · Mac, Slack", "at 14:50", "at 15:50"])

        let p = Presentation.detail(F.billing, now: F.now, timeZone: F.tz)
        XCTAssertTrue(p.isPermission)
        XCTAssertEqual(p.chip, "Permission · 3m")
        XCTAssertEqual(p.permissionAction, .jump)
        XCTAssertEqual(p.commandTool, "Bash")
        XCTAssertEqual(p.why, F.billing.lastReply)

        let noJump = Session(sid: "n", short: "ab12", name: "n", folder: "n", cwd: "/n", state: .needsYou, reason: "permission", mission: "m")
        XCTAssertEqual(Presentation.detail(noJump, now: F.now, timeZone: F.tz).permissionAction, .copyAttach)
        let nothing = Session(sid: "z", name: "z", folder: "z", cwd: "/z", state: .needsYou, reason: "permission", mission: "m")
        let dz = Presentation.detail(nothing, now: F.now, timeZone: F.tz)
        XCTAssertNil(dz.permissionAction)
        XCTAssertEqual(dz.actions, [.mute(muted: false), .copyResume])
    }

    func testHistoryLegend() {
        let h = Presentation.history(F.m3aModel().detailHistory, now: F.now, timeZone: F.tz)
        XCTAssertEqual(h?.since, "Since 13:58")
        XCTAssertEqual(h?.legend, ["Working 22m", "Waiting on you 12m"])
    }

    /// I3: info and warn problems are grey cards; errors come first.
    func testCardsOrderAndSeverity() {
        let snap = Snapshot(sessions: [], signals: .empty, problems: [F.beforeInstall, F.cannotList])
        let cards = Presentation.cards(snapshot: snap, now: F.now, agentReachable: true, notice: nil, timeZone: F.tz)
        XCTAssertEqual(cards, [.problem(F.cannotList), .problem(F.beforeInstall)])
        XCTAssertEqual(Presentation.cards(snapshot: snap, now: F.now, agentReachable: false, notice: .general, timeZone: F.tz), [.agentDown, .notice(.general)])
    }

    func testProblemButtons() {
        XCTAssertEqual(Presentation.problemButtons(F.cannotList), [.copyCommand("claude update"), .runChecks])
        XCTAssertEqual(Presentation.problemButtons(F.beforeInstall), [])
        XCTAssertEqual(Presentation.problemButtons(F.slackRejected), [.connectSlack])
        let missing = Problem(id: "claude_missing", severity: "error", title: "t", detail: "d", action: "doctor")
        XCTAssertEqual(Presentation.problemButtons(missing), [.runChecks])
    }

    func testPausedDailyLimitAndQuietCards() {
        let paused = F.m5Paused()
        XCTAssertEqual(paused.cards, [.paused(until: "15:32", left: "58m")])
        XCTAssertEqual(F.m5DailyLimit().cards, [.dailyLimit(max: 20)])
        let quiet = F.m5Quiet()
        XCTAssertEqual(quiet.cards, [.quiet(until: "08:00", catchup: "docs will get one message at 08:00 if it is still waiting.", canNotify: true)])
    }

    /// Round 1: until the settings window (M5), Settings… and the daily-limit card give the
    /// command that changes a setting, and say how to see them all.
    func testSettingsWordsGiveTheConfigCommand() {
        XCTAssertEqual(SettingsNotice.general.command, "watchkeeper config set <key> <value>")
        XCTAssertTrue(SettingsNotice.general.detail.contains("watchkeeper config list"))
        XCTAssertTrue(Copy.dailyLimitDetail.contains("watchkeeper config set notify_daily_max"))
        XCTAssertFalse(Copy.dailyLimitDetail.contains("in Settings"), "there is no settings window to raise it in")
    }

    /// "Notify me anyway" shows only when a ping would really go out.
    func testNotifyAnywayTargets() {
        let quiet = F.m5Quiet()
        XCTAssertEqual(Presentation.notifyAnywayTargets(snapshot: quiet.snapshot, now: quiet.now).map(\.folder), ["docs"])
        let s = quiet.snapshot.signals
        func with(_ signals: Signals, sessions: [Session]? = nil) -> [Session] {
            Presentation.notifyAnywayTargets(snapshot: Snapshot(sessions: sessions ?? quiet.snapshot.sessions, signals: signals, problems: []), now: quiet.now)
        }
        XCTAssertEqual(with(Signals(pausedUntil: quiet.now + 60, quietUntil: s.quietUntil, quietCatchup: s.quietCatchup)), [], "paused")
        XCTAssertEqual(with(Signals(quietUntil: s.quietUntil, sentToday: 20, dailyMax: 20, quietCatchup: s.quietCatchup)), [], "daily cap")
        XCTAssertEqual(with(Signals(quietUntil: s.quietUntil)), [], "not in the catch-up list")
        let muted = quiet.snapshot.sessions.map {
            Session(sid: $0.sid, name: $0.name, folder: $0.folder, cwd: $0.cwd, state: $0.state, reason: $0.reason, mission: $0.mission, muted: true)
        }
        XCTAssertEqual(with(s, sessions: muted), [], "muted")
    }

    /// Native plan Part A item 6 and triage M1: the basic summary is Goal = mission, Next = next.
    func testLogbookCard() {
        let ai = Presentation.logbookCard(F.m4Entries[0])
        XCTAssertEqual(ai.fields.map(\.label), ["Goal", "Done", "Next", "Blocked"])
        XCTAssertEqual(ai.writtenBy, "Summary written by Haiku")
        let basic = LogbookEntry(sid: "s", folder: "api", mission: "fix flaky test", state: "idle", next: "open the PR", resumeCmd: "x")
        let card = Presentation.logbookCard(basic)
        XCTAssertEqual(card.fields.map(\.label), ["Goal", "Next"])
        XCTAssertEqual(card.fields.map(\.value), ["fix flaky test", "open the PR"])
        XCTAssertNil(card.writtenBy)
        XCTAssertEqual(Presentation.timeSpan(F.m4Entries[0], timeZone: F.tz), "09:05 – 10:40")
        XCTAssertEqual(Copy.logbookRule(90), "A session gets an entry when it ends or sits idle for 1h 30m.")
    }

    func testBars() {
        let bars = Presentation.bars(days: F.m4Days, today: "2026-12-04", selected: "2026-12-04", timeZone: F.tz, maxHeight: 30, emptyHeight: 2, minHeight: 3)
        XCTAssertEqual(bars.count, 14)
        XCTAssertEqual(bars.first?.date, "2026-11-21")
        XCTAssertEqual(bars.map(\.height), [2, 2, 15, 23, 11, 26, 19, 2, 4, 23, 30, 19, 26, 23])
        XCTAssertEqual(bars.filter(\.selected).map(\.date), ["2026-12-04"])
    }

    /// Round 1: each logbook bar reads its day and count to VoiceOver.
    func testBarLabels() {
        let bars = Presentation.bars(days: F.m4Days, today: "2026-12-04", selected: "2026-12-04", timeZone: F.tz, maxHeight: 30, emptyHeight: 2, minHeight: 3)
        XCTAssertEqual(Presentation.barLabel(bars[13], today: "2026-12-04", timeZone: F.tz), "Today · Fri 4 Dec, 6 sessions")
        XCTAssertEqual(Presentation.barLabel(bars[0], today: "2026-12-04", timeZone: F.tz), "Sat 21 Nov, no sessions")
        let one = LogbookBar(date: "2026-12-01", count: 1, height: 3, selected: false)
        XCTAssertEqual(Presentation.barLabel(one, today: "2026-12-04", timeZone: F.tz), "Tue 1 Dec, 1 session")
    }

    func testKeyMap() {
        XCTAssertEqual(PanelKey.from(keyCode: 18, modifiers: .command, characters: "1", typing: false), .sessionsTab)
        XCTAssertEqual(PanelKey.from(keyCode: 19, modifiers: .command, characters: "2", typing: true), .logbookTab)
        XCTAssertEqual(PanelKey.from(keyCode: 3, modifiers: .command, characters: "f", typing: false), .search)
        XCTAssertEqual(PanelKey.from(keyCode: 43, modifiers: .command, characters: ",", typing: false), .settings)
        XCTAssertEqual(PanelKey.from(keyCode: 53, modifiers: [], characters: nil, typing: true), .escape)
        XCTAssertEqual(PanelKey.from(keyCode: 125, modifiers: [], characters: nil, typing: false), .down)
        XCTAssertNil(PanelKey.from(keyCode: 125, modifiers: [], characters: nil, typing: true), "arrows move the caret while typing")
        XCTAssertEqual(PanelKey.from(keyCode: 49, modifiers: [], characters: " ", typing: false), .space)
        XCTAssertNil(PanelKey.from(keyCode: 49, modifiers: [], characters: " ", typing: true))
        XCTAssertEqual(PanelKey.from(keyCode: 36, modifiers: [], characters: "\r", typing: false), .enter)
    }

    /// Round 1: with a button focused by Tab (Full Keyboard Access), Space and Return press that
    /// button; the panel takes the rest of its keys as before.
    func testKeyMapLeavesSpaceAndReturnToAFocusedControl() {
        for code: UInt16 in [36, 76, 49] {
            XCTAssertNil(PanelKey.from(keyCode: code, modifiers: [], characters: nil, typing: false, controlFocused: true), "\(code)")
        }
        XCTAssertEqual(PanelKey.from(keyCode: 125, modifiers: [], characters: nil, typing: false, controlFocused: true), .down)
        XCTAssertEqual(PanelKey.from(keyCode: 53, modifiers: [], characters: nil, typing: false, controlFocused: true), .escape)
        XCTAssertEqual(PanelKey.from(keyCode: 18, modifiers: .command, characters: "1", typing: false, controlFocused: true), .sessionsTab)
        XCTAssertEqual(PanelKey.from(keyCode: 36, modifiers: [], characters: "\r", typing: false, controlFocused: false), .enter)
    }

    /// The focus tracker the buttons report to: any focused control counts, and a reset (panel
    /// opened or closed) forgets them all.
    @MainActor
    func testControlFocusTracksFocusedButtons() {
        let f = ControlFocus()
        let a = UUID(), b = UUID()
        XCTAssertFalse(f.any)
        f.set(a, focused: true)
        f.set(b, focused: true)
        f.set(a, focused: false)
        XCTAssertTrue(f.any, "b still has focus")
        f.set(b, focused: false)
        XCTAssertFalse(f.any)
        f.set(a, focused: true)
        f.reset()
        XCTAssertFalse(f.any)
    }
}
