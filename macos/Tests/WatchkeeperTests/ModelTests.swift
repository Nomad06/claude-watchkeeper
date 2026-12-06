import XCTest
@testable import WatchkeeperCore

final class ModelTests: XCTestCase {
    func testAgeFormattingMatchesSpec() {
        XCTAssertEqual(Format.age(seconds: -5), "0m")
        XCTAssertEqual(Format.age(seconds: 42), "0m")
        XCTAssertEqual(Format.age(seconds: 12 * 60), "12m")
        XCTAssertEqual(Format.age(seconds: 65 * 60), "1h 5m")
        XCTAssertEqual(Format.age(seconds: 120 * 60), "2h")
    }

    func testVoiceOverRowMatchesDoneWhen() {
        let now: Int64 = 1_764_847_920
        let docs = Session(
            sid: "7c2e",
            name: "docs",
            folder: "docs",
            cwd: "/Users/you/code/docs",
            state: .needsYou,
            reason: "question",
            mission: "update API reference",
            since: now - 12 * 60
        )
        XCTAssertEqual(
            Format.voiceOverRow(session: docs, now: now),
            "docs, needs you, 12 minutes, update API reference"
        )
    }

    func testCleanStripsControlCharacters() {
        XCTAssertEqual(Format.clean("a\u{1B}b\nc"), "a b c")
    }

    func testDecodeSnapshotJSON() throws {
        let json = """
        {
          "sessions": [
            {
              "sid": "s-1",
              "short": "s1",
              "name": "docs",
              "folder": "docs",
              "cwd": "/tmp/docs",
              "group": 1,
              "state": "needs-you",
              "reason": "question",
              "mission": "update API reference",
              "next": "approve table",
              "since": 1764847200,
              "stale": false,
              "muted": false,
              "started_at": 1764845400,
              "stamp": 1764847200,
              "logbook_due_at": 1764850800,
              "terminal": {"label": "iTerm2 · tab 3", "program": "iTerm.app", "tmux_pane": null},
              "capabilities": {"jump": "iterm2", "reply": false, "answer": false},
              "pings": {
                "sent": [{"level": 1, "at": 1764847800, "channels": ["desktop", "slack"]}],
                "next": {"level": 2, "due": 1764849000},
                "steps": [
                  {"level": 1, "minutes": 10, "due": 1764847800, "channels": ["desktop", "slack"], "sent_at": 1764847800},
                  {"level": 2, "minutes": 30, "due": 1764849000, "channels": ["desktop", "slack"]}
                ]
              }
            }
          ],
          "signals": {
            "paused_until": null,
            "quiet_until": null,
            "sent_today": 1,
            "daily_max": 20,
            "channels": [{"id": "desktop", "label": "Mac", "on": true}],
            "slack": {"mode": "webhook", "connected": false, "stored_in": null, "channel_name": null},
            "last_test_at": null,
            "scheduled": [],
            "sent": [],
            "quiet_catchup": []
          },
          "problems": []
        }
        """
        let snap = try JSONDecoder().decode(Snapshot.self, from: Data(json.utf8))
        XCTAssertEqual(snap.sessions.count, 1)
        XCTAssertEqual(snap.sessions[0].capabilities.jump, "iterm2")
        XCTAssertEqual(snap.sessions[0].pings?.steps.count, 2)
        XCTAssertEqual(snap.signals.channelSummary, "Mac")
    }
}
