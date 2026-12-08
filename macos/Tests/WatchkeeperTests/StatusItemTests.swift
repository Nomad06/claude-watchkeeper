import XCTest
@testable import WatchkeeperCore

@MainActor
final class StatusItemTests: XCTestCase {
    private let now: Int64 = 1_760_000_000

    private func makeSession(
        sid: String,
        state: SessionState,
        since: Int64? = nil,
        stale: Bool = false
    ) -> Session {
        Session(
            sid: sid,
            short: String(sid.prefix(6)),
            name: sid,
            folder: "proj",
            cwd: "/tmp/proj",
            group: state.group,
            state: state,
            reason: state == .needsYou ? "question" : "",
            mission: "work",
            since: since,
            stale: stale,
            muted: false,
            capabilities: SessionCapabilities()
        )
    }

    func testPrecedenceOrder() {
        let staleWaiting = makeSession(sid: "s1", state: .needsYou, since: now - 18 * 60, stale: true)
        let doneSession = makeSession(sid: "s2", state: .done, since: now - 120)
        let workingSession = makeSession(sid: "s3", state: .working, since: now - 30)

        // 1. Agent unreachable -> needsFixing beats everything
        let unreachable = Snapshot(
            sessions: [staleWaiting],
            signals: Signals(pausedUntil: now + 600, quietUntil: now + 600),
            problems: []
        )
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: unreachable, now: now, agentReachable: false),
            .needsFixing
        )

        // 1b. Problems in snapshot -> needsFixing beats paused/quiet
        let withProblem = Snapshot(
            sessions: [staleWaiting],
            signals: Signals(pausedUntil: now + 600),
            problems: [DesignFixtures.cannotList]
        )
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: withProblem, now: now, agentReachable: true),
            .needsFixing
        )

        // 2. Paused beats quiet & waiting
        let pausedSnap = Snapshot(
            sessions: [staleWaiting],
            signals: Signals(pausedUntil: now + 300, quietUntil: now + 600),
            problems: []
        )
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: pausedSnap, now: now, agentReachable: true),
            .paused(waitingCount: 1)
        )

        // 3. Quiet beats waiting
        let quietSnap = Snapshot(
            sessions: [staleWaiting],
            signals: Signals(quietUntil: now + 600),
            problems: []
        )
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: quietSnap, now: now, agentReachable: true),
            .quiet(waitingCount: 1)
        )

        // 4. Waiting + longest stale duration beats done
        let waitingSnap = Snapshot(
            sessions: [staleWaiting, doneSession],
            signals: .empty,
            problems: []
        )
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: waitingSnap, now: now, agentReachable: true),
            .waiting(count: 1, longestStaleWait: "18m")
        )

        // 4b. Waiting without stale -> no wait string
        let freshWaiting = makeSession(sid: "s4", state: .blocked, since: now - 90, stale: false)
        let freshSnap = Snapshot(sessions: [freshWaiting], signals: .empty, problems: [])
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: freshSnap, now: now, agentReachable: true),
            .waiting(count: 1, longestStaleWait: nil)
        )

        // 5. Done beats open
        let doneSnap = Snapshot(sessions: [doneSession, workingSession], signals: .empty, problems: [])
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: doneSnap, now: now, agentReachable: true),
            .done(count: 1)
        )

        // 6. Open only
        let openSnap = Snapshot(sessions: [workingSession], signals: .empty, problems: [])
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: openSnap, now: now, agentReachable: true),
            .open(count: 1)
        )

        // 7. Clear
        XCTAssertEqual(
            StatusItemPresentation.resolve(snapshot: .empty, now: now, agentReachable: true),
            .clear
        )
    }

    /// I3: warn and info problems never turn the icon red; the waiting pill stays.
    func testInfoAndWarnProblemsDoNotTurnTheIconRed() {
        let waiting = makeSession(sid: "s1", state: .needsYou, since: now - 60)
        for p in [DesignFixtures.beforeInstall, DesignFixtures.slackRejected] {
            let snap = Snapshot(sessions: [waiting], signals: .empty, problems: [p])
            XCTAssertEqual(
                StatusItemPresentation.resolve(snapshot: snap, now: now, agentReachable: true),
                .waiting(count: 1, longestStaleWait: nil),
                p.id
            )
        }
        let both = Snapshot(sessions: [waiting], signals: .empty, problems: [DesignFixtures.beforeInstall, DesignFixtures.cannotList])
        XCTAssertEqual(StatusItemPresentation.resolve(snapshot: both, now: now, agentReachable: true), .needsFixing)
    }

    /// Tokens `menu_bar.longest_wait.when`: the wait shows when the oldest waiting session is
    /// stale, not when any is.
    func testLongestWaitFollowsTheOldestWaitingSession() {
        let oldFresh = makeSession(sid: "a", state: .needsYou, since: now - 40 * 60, stale: false)
        let newStale = makeSession(sid: "b", state: .blocked, since: now - 20 * 60, stale: true)
        let snap = Snapshot(sessions: [oldFresh, newStale], signals: .empty, problems: [])
        XCTAssertEqual(StatusItemPresentation.resolve(snapshot: snap, now: now, agentReachable: true), .waiting(count: 2, longestStaleWait: nil))
        let oldStale = makeSession(sid: "a", state: .needsYou, since: now - 41 * 60, stale: true)
        let snap2 = Snapshot(sessions: [oldStale, newStale], signals: .empty, problems: [])
        XCTAssertEqual(StatusItemPresentation.resolve(snapshot: snap2, now: now, agentReachable: true), .waiting(count: 2, longestStaleWait: "41m"))
    }

    /// RF-21 (plan §4 M4 "template anchor"): the anchor alone is a template image, so the menu
    /// bar tints it; every state with a pill, badge, check, count, bell or moon keeps drawing the
    /// anchor in the menu bar's label color next to its colored parts.
    func testOnlyTheAnchorAloneIsATemplateImage() {
        let cases: [StatusItemPresentation] = [
            .clear, .open(count: 2), .waiting(count: 3, longestStaleWait: nil),
            .waiting(count: 3, longestStaleWait: "41m"), .done(count: 2), .paused(waitingCount: 0),
            .paused(waitingCount: 3), .quiet(waitingCount: 1), .needsFixing,
        ]
        for c in cases {
            for mode in [MenuBarAppearance.light, .dark] {
                let image = StatusItemRenderer.render(presentation: c, appearance: mode)
                XCTAssertEqual(image.isTemplate, c == .clear, "\(c) \(mode)")
            }
        }
    }

    func testRendersNonEmptyImagesForLightAndDark() {
        let cases: [StatusItemPresentation] = [
            .needsFixing,
            .paused(waitingCount: 2),
            .quiet(waitingCount: 0),
            .waiting(count: 2, longestStaleWait: "18m"),
            .done(count: 3),
            .open(count: 1),
            .clear,
        ]
        for c in cases {
            for mode in [MenuBarAppearance.light, .dark] {
                let image = StatusItemRenderer.render(presentation: c, appearance: mode)
                XCTAssertGreaterThan(image.size.width, 16)
                XCTAssertGreaterThan(image.size.height, 12)
                XCTAssertNotNil(image.tiffRepresentation)
            }
        }
    }
}
