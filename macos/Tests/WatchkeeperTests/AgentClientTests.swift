import Darwin
import Foundation
import XCTest
@testable import WatchkeeperCore

private final class MockAgentServer: @unchecked Sendable {
    let socketPath: String
    private let listenFD: Int32
    private var thread: Thread?
    private var stopFlag = false

    init() throws {
        socketPath = "/tmp/wkm4-test-\(getpid())-\(Int.random(in: 1000...9999)).sock"
        unlink(socketPath)
        listenFD = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard listenFD >= 0 else { throw AgentClientError.connectFailed }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &addr.sun_path) { ptr in
            ptr.initializeMemory(as: UInt8.self, repeating: 0)
            for (i, b) in socketPath.utf8.enumerated() where i + 1 < ptr.count {
                ptr[i] = b
            }
        }
        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                Darwin.bind(listenFD, sa, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bound == 0, Darwin.listen(listenFD, 8) == 0 else {
            Darwin.close(listenFD)
            throw AgentClientError.connectFailed
        }
    }

    func start() {
        let t = Thread { [weak self] in
            self?.serve()
        }
        thread = t
        t.start()
    }

    func stop() {
        stopFlag = true
        Darwin.close(listenFD)
        unlink(socketPath)
    }

    private func serve() {
        while !stopFlag {
            var p = pollfd(fd: listenFD, events: Int16(POLLIN), revents: 0)
            let n = Darwin.poll(&p, 1, 100)
            if n <= 0 { continue }
            let conn = Darwin.accept(listenFD, nil, nil)
            if conn < 0 { continue }
            handle(conn: conn)
        }
    }

    private func handle(conn: Int32) {
        var buf = [UInt8](repeating: 0, count: 4096)
        let n = Darwin.read(conn, &buf, buf.count)
        guard n > 0 else {
            Darwin.close(conn)
            return
        }
        let reqData = Data(buf[0..<n].prefix(while: { $0 != 0x0A }))
        guard let obj = try? JSONSerialization.jsonObject(with: reqData) as? [String: Any],
              let op = obj["op"] as? String else {
            Darwin.close(conn)
            return
        }
        let id = obj["id"] ?? 0
        switch op {
        case "snapshot":
            let reply: [String: Any] = [
                "id": id,
                "ok": true,
                "sessions": [],
                "signals": [
                    "paused_until": NSNull(),
                    "quiet_until": NSNull(),
                    "sent_today": 0,
                    "daily_max": 20,
                    "channels": [["id": "desktop", "label": "Mac", "on": true]],
                    "slack": ["mode": "webhook", "connected": false, "stored_in": NSNull(), "channel_name": NSNull()],
                    "last_test_at": NSNull(),
                    "scheduled": [],
                    "sent": [],
                    "quiet_catchup": [],
                ],
                "problems": [],
            ]
            send(conn: conn, obj: reply)
            Darwin.close(conn)
        case "open_in_new_tab":
            send(conn: conn, obj: ["id": id, "ok": false, "error": "unsupported"])
            Darwin.close(conn)
        case "subscribe":
            send(conn: conn, obj: ["id": id, "ok": true])
            send(conn: conn, obj: ["event": "problems", "problems": []])
            Thread.sleep(forTimeInterval: 0.3)
            Darwin.close(conn)
        default:
            send(conn: conn, obj: ["id": id, "ok": true])
            Darwin.close(conn)
        }
    }

    private func send(conn: Int32, obj: [String: Any]) {
        guard var data = try? JSONSerialization.data(withJSONObject: obj) else { return }
        data.append(0x0A)
        data.withUnsafeBytes { raw in
            if let base = raw.baseAddress {
                _ = Darwin.write(conn, base, data.count)
            }
        }
    }
}

final class AgentClientTests: XCTestCase {
    func testSnapshotAndServerError() async throws {
        let server = try MockAgentServer()
        server.start()
        defer { server.stop() }

        let client = UnixAgentClient(socketURL: URL(fileURLWithPath: server.socketPath))
        let snap = try await client.snapshot()
        XCTAssertTrue(snap.sessions.isEmpty)
        XCTAssertEqual(snap.signals.dailyMax, 20)

        do {
            _ = try await client.openInNewTab(sid: "s-1", check: true)
            XCTFail("expected serverError")
        } catch let err as AgentClientError {
            XCTAssertEqual(err, .serverError(code: "unsupported", message: nil))
        }
    }

    func testSubscribeReceivesConnectedAndEvents() async throws {
        let server = try MockAgentServer()
        server.start()
        defer { server.stop() }

        let client = UnixAgentClient(socketURL: URL(fileURLWithPath: server.socketPath))
        let exp = expectation(description: "received problems event")
        final class Flag: @unchecked Sendable { var done = false }
        let flag = Flag()
        client.startSubscription { event in
            if case .problems = event, !flag.done {
                flag.done = true
                exp.fulfill()
            }
        }
        await fulfillment(of: [exp], timeout: 5.0)
        client.stopSubscription()
    }
}
