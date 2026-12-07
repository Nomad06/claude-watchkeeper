import XCTest
@testable import WatchkeeperCore

/// I9: control visibility, jump fallback and toasts, with a fake agent, clipboard and
/// workspace (no socket, no real clipboard, nothing opened).
@MainActor
final class AppModelTests: XCTestCase {
    typealias F = DesignFixtures

    private func make(
        _ snapshot: Snapshot = Snapshot(sessions: F.m2Sessions, signals: F.m2Signals, problems: []),
        transport: FakeTransport = FakeTransport()
    ) -> (AppModel, FakeTransport, FakePasteboard, FakeSystem) {
        let pb = FakePasteboard()
        let sys = FakeSystem()
        transport.snapshotResult = .success(snapshot)
        let m = F.model(snapshot, client: transport, pasteboard: pb, system: sys)
        return (m, transport, pb, sys)
    }

    func testJumpThatWorksClosesThePanel() async {
        let (m, t, pb, _) = make()
        var closed = false
        m.onRequestClose = { closed = true }
        await m.jump(sid: F.docs.sid)
        XCTAssertTrue(closed)
        XCTAssertEqual(t.calls, ["jump \(F.docs.sid)"])
        XCTAssertEqual(pb.copied, [])
        XCTAssertNil(m.toast)
    }

    func testJumpFallbackCopiesTheAttachCommandOnce() async {
        let t = FakeTransport()
        t.jumpResult = .success(JumpResponse(ok: true, method: "fallback", app: "Ghostty", front: true, command: "claude attach 9c1e", copied: false, error: nil))
        let (m, _, pb, _) = make(transport: t)
        var closed = false
        m.onRequestClose = { closed = true }
        await m.jump(sid: F.billing.sid)
        XCTAssertFalse(closed, "a fallback keeps the panel open to show what happened")
        XCTAssertEqual(pb.copied, ["claude attach 9c1e"])
        XCTAssertEqual(m.toast, "Copied the attach command: claude attach 9c1e")

        t.jumpResult = .success(JumpResponse(ok: true, method: "fallback", app: "Ghostty", front: true, command: "claude attach 9c1e", copied: true, error: nil))
        await m.jump(sid: F.billing.sid)
        XCTAssertEqual(pb.copied, ["claude attach 9c1e"], "the agent already copied it")

        t.jumpResult = .success(JumpResponse(ok: true, method: "fallback", app: "Ghostty", front: true, command: nil, copied: nil, error: nil))
        await m.jump(sid: F.billing.sid)
        XCTAssertEqual(m.toast, "Brought Ghostty to the front")
    }

    func testJumpErrorsBecomeToasts() async {
        let cases: [(String, String)] = [
            ("denied", Copy.jumpDenied), ("detached", Copy.jumpDetached), ("gone", Copy.jumpGone), ("other", Copy.jumpFailed),
        ]
        for (code, toast) in cases {
            let t = FakeTransport()
            t.jumpResult = .failure(.serverError(code: code, message: nil))
            let (m, _, _, _) = make(transport: t)
            await m.jump(sid: F.docs.sid)
            XCTAssertEqual(m.toast, toast, code)
        }
        let t = FakeTransport()
        t.jumpResult = .failure(.connectFailed)
        let (m, _, _, _) = make(transport: t)
        await m.jump(sid: F.docs.sid)
        XCTAssertEqual(m.toast, Copy.agentUnreachable)
    }

    /// Rule 3: no attach command without `short`.
    func testCopyAttachNeedsShort() {
        let (m, _, pb, _) = make()
        m.copyAttach(F.docs)
        XCTAssertEqual(pb.copied, ["claude attach 4f2a"])
        XCTAssertEqual(m.toast, "Copied: claude attach 4f2a")
        m.copyAttach(F.m2Sessions[3])
        XCTAssertEqual(pb.copied.count, 1)
    }

    func testOpenFolderOnlyRevealsTheCwd() {
        let (m, _, _, sys) = make()
        m.perform(MoreAction.openFolder, on: F.docs)
        XCTAssertEqual(sys.revealed, ["/srv/code/docs"])
    }

    /// Triage M8: "Open in Terminal" uses the most recently started session's terminal.
    func testOpenInTerminalUsesTheMostRecentSession() {
        let (m, _, _, sys) = make(Snapshot(sessions: [F.docs, F.billing, F.infra], signals: .empty, problems: []))
        var closed = false
        m.onRequestClose = { closed = true }
        m.openInTerminal()
        XCTAssertEqual(sys.terminals, ["iTerm.app"], "docs started last (13:58)")
        XCTAssertTrue(closed)
        sys.terminalResult = false
        m.openInTerminal()
        XCTAssertEqual(m.toast, Copy.terminalNotFound)
        XCTAssertEqual(TerminalApps.bundleID(for: "ghostty"), "com.mitchellh.ghostty")
        XCTAssertEqual(TerminalApps.bundleID(for: nil), TerminalApps.fallback)
    }

    func testPauseFailureShowsAToastAndOpensThePanel() async {
        let t = FakeTransport()
        t.pauseError = .connectFailed
        let (m, _, _, _) = make(transport: t)
        var opened = false
        m.onRequestOpen = { opened = true }
        await m.pauseOneHour()
        XCTAssertEqual(t.calls, ["pause 60"])
        XCTAssertEqual(m.toast, Copy.pauseFailed)
        XCTAssertTrue(opened)
    }

    func testMuteRefreshesOrSaysItFailed() async {
        let (m, t, _, _) = make()
        await m.setMute(sid: F.infra.sid, on: true)
        XCTAssertEqual(t.calls, ["mute \(F.infra.sid) true", "snapshot"])
        t.muteError = .timeout
        await m.setMute(sid: F.infra.sid, on: false)
        XCTAssertEqual(m.toast, Copy.muteFailed)
    }

    /// "Notify me anyway": one `notify_now` per catch-up session; the toast tells the truth.
    /// "Change hours" (m5 quiet) opens the settings window on Notifications, where quiet hours
    /// are; Settings… opens it where it was. No notice in either case.
    func testChangeHoursOpensTheNotificationsSettings() {
        let m = F.m5Quiet()
        var opened: [SettingsSection?] = []
        m.onOpenSettings = { opened.append($0) }
        m.changeQuietHours()
        _ = m.handle(.settings)
        XCTAssertEqual(opened, [.notifications, nil])
        XCTAssertNil(m.notice)
    }

    func testNotifyAnyway() async {
        let quiet = F.m5Quiet()
        let (m, t, _, _) = make(quiet.snapshot)
        m.now = quiet.now
        await m.notifyAnyway()
        XCTAssertEqual(t.calls.filter { $0.hasPrefix("notify_now") }, ["notify_now \(F.docs.sid)"])
        XCTAssertEqual(m.toast, "Message sent for docs")

        let t2 = FakeTransport()
        t2.notifyResult[F.docs.sid] = .serverError(code: "not_waiting", message: nil)
        let (m2, _, _, _) = make(quiet.snapshot, transport: t2)
        m2.now = quiet.now
        await m2.notifyAnyway()
        XCTAssertEqual(m2.toast, "docs isn't waiting anymore")

        // Round 1: with two sessions in the catch-up, each result stays in the toast.
        let docs = quiet.snapshot.sessions[0]
        let api2 = Session(
            sid: "api2-sid", name: "api", folder: "api", cwd: "/srv/code/api", state: .needsYou,
            reason: "question", mission: "m", since: docs.since, capabilities: SessionCapabilities(jump: "iterm2")
        )
        let q = quiet.snapshot.signals
        let sig = Signals(
            quietUntil: q.quietUntil, sentToday: q.sentToday, dailyMax: q.dailyMax, channels: q.channels,
            quietCatchup: q.quietCatchup + [QuietCatchupRow(at: q.quietUntil ?? 0, sid: api2.sid, folder: "api")]
        )
        let t3 = FakeTransport()
        t3.notifyResult[api2.sid] = .serverError(code: "not_waiting", message: nil)
        let (m3, _, _, _) = make(Snapshot(sessions: [docs, api2], signals: sig, problems: []), transport: t3)
        m3.now = quiet.now
        await m3.notifyAnyway()
        XCTAssertEqual(m3.toast, "Message sent for docs\napi isn't waiting anymore")
    }

    /// Triage M9: the logbook file is the selected entry's own day, not the shown day.
    func testOpenLogbookFileUsesTheEntrysDay() async {
        let (m, t, _, sys) = make()
        let yesterday = LogbookEntry(sid: "old", folder: "api", startedAt: F.now - 86_400 - 3_600, endedAt: F.now - 86_400, resumeCmd: "x")
        m.searchOpen = true
        m.searchQuery = "api"
        m.searchResults = [yesterday]
        m.selectedLogbookID = yesterday.id
        await m.openLogbookFile()
        XCTAssertEqual(t.calls, ["logbook_path 2026-12-03"])
        XCTAssertEqual(sys.opened.map(\.path), ["/srv/logbook/2026-12-04.md"])

        t.logbookPathResult = ("/srv/logbook/2026-12-03.md", false)
        await m.openLogbookFile()
        XCTAssertEqual(m.toast, Copy.noLogbookFile)
    }

    /// Triage M7: the logbook rule uses `logbook_after`.
    func testLogbookAfterComesFromConfig() async {
        let t = FakeTransport()
        t.configValues["logbook_after"] = "45"
        let (m, _, _, _) = make(transport: t)
        await m.loadLogbookAfter()
        XCTAssertEqual(m.logbookAfterMinutes, 45)
        XCTAssertEqual(t.calls, ["config_get logbook_after"])
    }

    /// Entries are keyed by session and time, so one session's two entries stay apart.
    func testLogbookSelectionIsKeyedByEntry() async {
        let t = FakeTransport()
        let a = LogbookEntry(sid: "same", folder: "api", startedAt: F.at(9, 0), endedAt: F.at(10, 0), resumeCmd: "x")
        let b = LogbookEntry(sid: "same", folder: "api", startedAt: F.at(11, 0), endedAt: F.at(12, 0), resumeCmd: "x")
        t.logbookEntries = [a, b]
        t.openTabResult = .success(OpenTabResponse(ok: false, method: nil, error: "unsupported"))
        let (m, _, _, _) = make(transport: t)
        await m.loadLogbook(date: "2026-12-04")
        XCTAssertEqual(m.selectedLogbookID, a.id)
        XCTAssertFalse(m.canResumeInNewTab, "Resume in new tab hides when the agent can't open a tab")
        await m.selectLogbookEntry(b)
        XCTAssertEqual(m.selectedLogbookEntry, b)
        XCTAssertNotEqual(a.id, b.id)
    }

    func testTruncatedComesThroughFromTheAgent() {
        let (m, _, _, _) = make()
        m.apply(.sessions([F.docs], truncated: true))
        XCTAssertTrue(m.truncated)
        let line = #"{"event":"sessions","sessions":[],"truncated":true}"#
        XCTAssertEqual(UnixAgentClient.decodeEvent(Data(line.utf8)), .sessions([], truncated: true))
        let plain = #"{"event":"sessions","sessions":[]}"#
        XCTAssertEqual(UnixAgentClient.decodeEvent(Data(plain.utf8)), .sessions([], truncated: false))
    }

    // MARK: Keyboard and settings

    func testKeys() {
        let (m, _, _, _) = make()
        var opened = 0
        m.onOpenSettings = { _ in opened += 1 }
        XCTAssertEqual(m.handle(.settings), .handled)
        XCTAssertEqual(opened, 1, "Settings… opens the settings window")
        XCTAssertNil(m.notice, "no notice in its place")
        m.showNotice(.slack)
        XCTAssertEqual(m.handle(.escape), .handled)
        XCTAssertNil(m.notice)
        XCTAssertEqual(m.handle(.escape), .closePanel)

        XCTAssertEqual(m.selectedSessionID, F.docs.sid)
        _ = m.handle(.down)
        XCTAssertEqual(m.selectedSessionID, F.billing.sid)
        _ = m.handle(.space)
        XCTAssertEqual(m.route, .detail(sid: F.billing.sid))
        XCTAssertEqual(m.handle(.escape), .handled)
        XCTAssertEqual(m.route, .sessions)
        _ = m.handle(.logbookTab)
        XCTAssertEqual(m.route, .logbook)
        _ = m.handle(.sessionsTab)
        XCTAssertEqual(m.route, .sessions)
    }

    func testEnterOnARowWithNoControlOpensDetails() {
        let bare = Session(sid: "z", name: "z", folder: "z", cwd: "/z", state: .needsYou, reason: "question", mission: "m")
        let (m, t, pb, _) = make(Snapshot(sessions: [bare], signals: .empty, problems: []))
        XCTAssertEqual(m.handle(.enter), .handled)
        XCTAssertEqual(m.route, .detail(sid: "z"))
        XCTAssertEqual(pb.copied, [])
        XCTAssertFalse(t.calls.contains { $0.hasPrefix("jump") })
    }

    /// Rule 3 (round 1): while the agent is down the stale list, its keys and its actions are gone;
    /// only Esc and Settings… still work.
    func testAgentDownHidesTheStaleListAndItsKeys() {
        let (m, t, pb, sys) = make()
        m.route = .detail(sid: F.docs.sid)
        m.apply(.connected(false))
        XCTAssertEqual(m.screen, .agentDown, "no session detail either")
        XCTAssertTrue(m.groups.isEmpty, "no stale rows")
        XCTAssertEqual(m.cards, [.agentDown])
        for key in [PanelKey.enter, .space, .up, .down, .left, .right, .logbookTab, .sessionsTab, .search] {
            XCTAssertEqual(m.handle(key), .ignored, "\(key)")
        }
        m.apply(.connected(true))
        XCTAssertEqual(m.screen, .detail(sid: F.docs.sid), "back where it was once the agent answers")
        m.apply(.connected(false))

        XCTAssertEqual(m.handle(.settings), .ignored, "the settings window needs the agent")
        XCTAssertEqual(m.cards, [.agentDown])
        // A notice opened before the agent went down still closes with Esc.
        m.showNotice(.slack)
        XCTAssertEqual(m.cards, [.agentDown, .notice(.slack)])
        XCTAssertEqual(m.handle(.escape), .handled)
        XCTAssertNil(m.notice)
        XCTAssertEqual(m.handle(.escape), .closePanel)
        XCTAssertEqual(t.calls, [], "nothing sent to the agent")
        XCTAssertEqual(pb.copied, [])
        XCTAssertEqual(sys.terminals.count, 0)
    }

    /// Rule 3: the settings window loads and saves through the agent, so while the agent is down
    /// nothing offers it (right-click Settings…, the sliders button, ⌘,, Change hours); once the
    /// agent answers again, all of them open it.
    func testSettingsIsOfferedOnlyWhileTheAgentAnswers() {
        let m = F.m5Quiet()
        var opened: [SettingsSection?] = []
        m.onOpenSettings = { opened.append($0) }
        m.apply(.connected(false))
        XCTAssertFalse(m.canOpenSettings, "right-click Settings… and the sliders button are off")
        XCTAssertEqual(m.handle(.settings), .ignored)
        m.openSettings()
        m.changeQuietHours()
        XCTAssertEqual(opened, [], "no window while the agent is down")

        m.apply(.connected(true))
        XCTAssertTrue(m.canOpenSettings)
        XCTAssertEqual(m.handle(.settings), .handled)
        m.changeQuietHours()
        XCTAssertEqual(opened, [nil, .notifications])
    }

    /// Esc on the Logbook never clears a Settings notice the Logbook doesn't show.
    func testEscapeOnTheLogbookKeepsTheHiddenNotice() {
        let (m, _, _, _) = make()
        m.showNotice(.slack)
        _ = m.handle(.logbookTab)
        XCTAssertEqual(m.handle(.escape), .closePanel)
        XCTAssertEqual(m.notice, .slack)
    }

    /// I3: an info problem with sessions running isn't "nothing running" and isn't red.
    func testNothingRunningAndErrors() {
        XCTAssertTrue(F.m5NothingRunning().isNothingRunning)
        let info = F.model(Snapshot(sessions: [], signals: .empty, problems: [F.beforeInstall]))
        XCTAssertTrue(info.isNothingRunning)
        XCTAssertFalse(info.hasErrorProblem)
        XCTAssertFalse(F.m5NeedsFixing().isNothingRunning)
        XCTAssertFalse(F.agentDown().isNothingRunning)
    }
}
