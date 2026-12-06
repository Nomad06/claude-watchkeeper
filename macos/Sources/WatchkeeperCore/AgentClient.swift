import Darwin
import Foundation

public enum AgentEvent: Sendable {
    case sessions([Session])
    case signals(Signals)
    case problems([Problem])
    case postNotification(BannerPayload)
    case dismissNotification(id: String)
    case connected(Bool)
}

public enum AgentClientError: Error, Sendable, Equatable {
    case socketPathTooLong
    case connectFailed
    case requestTooLarge
    case timeout
    case invalidResponse
    case serverError(code: String, message: String?)
}

public protocol AgentTransport: Sendable {
    func snapshot() async throws -> Snapshot
    func refresh() async throws
    func jump(sid: String) async throws -> JumpResponse
    func openInNewTab(sid: String, check: Bool) async throws -> OpenTabResponse
    func reply(sid: String, text: String, via: String) async throws -> String
    func answer(sid: String, choice: String, reason: String?, via: String) async throws -> String
    func attachCommand(sid: String) async throws -> String
    func resumeCommand(sid: String) async throws -> String
    func mute(sid: String, on: Bool) async throws
    func pause(minutes: Int) async throws -> Int64?
    func resume() async throws
    func notifyNow(sid: String) async throws
    func logbook(date: String) async throws -> [LogbookEntry]
    func logbookRange(from: String, to: String) async throws -> [LogbookDayCount]
    func logbookSearch(query: String, days: Int) async throws -> [LogbookEntry]
    func logbookPath(date: String) async throws -> (path: String, exists: Bool)
    func history(sid: String) async throws -> [HistorySegment]
    func transcriptTail(sid: String, turns: Int) async throws -> [TranscriptTurn]
    func doctor() async throws -> [DoctorCheck]
    func ack(notificationID: String) async throws
    func configList() async throws -> [SettingItem]
    func configSet(key: String, value: String) async throws -> String
    func configReset(key: String) async throws -> String
    func rulesGet() async throws -> [FolderRule]
    func rulesSet(rules: [FolderRule]) async throws
    func testNotify(channel: String) async throws
    func dataStats() async throws -> DataStats
    func startSubscription(onEvent: @escaping @Sendable (AgentEvent) -> Void)
    func stopSubscription()
}

/// POSIX AF_UNIX newline-delimited JSON client for `~/.claude/watchkeeper/agent.sock`.
public final class UnixAgentClient: AgentTransport, @unchecked Sendable {
    public static let sockMax = 103
    public static let requestLineMax = 65_536
    public static let replyLineMax = 1 << 20

    public let socketURL: URL
    private let lock = NSLock()
    private var nextID: Int = 1
    private var subStop = false
    private var subThread: Thread?

    public init(socketURL: URL? = nil) {
        if let socketURL {
            self.socketURL = socketURL
        } else {
            self.socketURL = Self.defaultSocketURL()
        }
    }

    public static func defaultSocketURL(
        env: [String: String] = ProcessInfo.processInfo.environment,
        home: URL = FileManager.default.homeDirectoryForCurrentUser
    ) -> URL {
        let root: URL
        if let dir = env["WATCHKEEPER_DIR"], !dir.isEmpty {
            root = URL(fileURLWithPath: dir, isDirectory: true)
        } else {
            root = home.appendingPathComponent(".claude/watchkeeper", isDirectory: true)
        }
        return root.appendingPathComponent("agent.sock")
    }

    private func allocID() -> Int {
        lock.lock()
        defer { lock.unlock() }
        let id = nextID
        nextID += 1
        return id
    }

    public func snapshot() async throws -> Snapshot {
        let data = try await sendRequest(["op": "snapshot"], timeout: 5.0)
        return try JSONDecoder().decode(Snapshot.self, from: data)
    }

    public func refresh() async throws {
        _ = try await sendRequest(["op": "refresh"], timeout: 12.0)
    }

    public func jump(sid: String) async throws -> JumpResponse {
        let data = try await sendRequest(["op": "jump", "sid": sid], timeout: 12.0)
        return try JSONDecoder().decode(JumpResponse.self, from: data)
    }

    public func openInNewTab(sid: String, check: Bool) async throws -> OpenTabResponse {
        var req: [String: Any] = ["op": "open_in_new_tab", "sid": sid]
        if check {
            req["check"] = true
        }
        let data = try await sendRequest(req, timeout: 6.0)
        return try JSONDecoder().decode(OpenTabResponse.self, from: data)
    }

    public func reply(sid: String, text: String, via: String) async throws -> String {
        let data = try await sendRequest(
            ["op": "reply", "sid": sid, "text": text, "via": via],
            timeout: 12.0
        )
        struct Resp: Decodable { let method: String? }
        return try JSONDecoder().decode(Resp.self, from: data).method ?? "terminal"
    }

    public func answer(sid: String, choice: String, reason: String?, via: String) async throws -> String {
        var req: [String: Any] = ["op": "answer", "sid": sid, "choice": choice, "via": via]
        if let reason, !reason.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            req["reason"] = reason
        }
        let data = try await sendRequest(req, timeout: 12.0)
        struct Resp: Decodable { let method: String? }
        return try JSONDecoder().decode(Resp.self, from: data).method ?? "terminal"
    }

    public func attachCommand(sid: String) async throws -> String {
        let data = try await sendRequest(["op": "attach_command", "sid": sid], timeout: 3.0)
        struct Resp: Decodable { let command: String }
        return try JSONDecoder().decode(Resp.self, from: data).command
    }

    public func resumeCommand(sid: String) async throws -> String {
        let data = try await sendRequest(["op": "resume_command", "sid": sid], timeout: 3.0)
        struct Resp: Decodable { let command: String }
        return try JSONDecoder().decode(Resp.self, from: data).command
    }

    public func mute(sid: String, on: Bool) async throws {
        _ = try await sendRequest(["op": "mute", "sid": sid, "on": on], timeout: 3.0)
    }

    public func pause(minutes: Int = 60) async throws -> Int64? {
        let data = try await sendRequest(["op": "pause", "minutes": minutes], timeout: 3.0)
        struct Resp: Decodable { let paused_until: Int64? }
        return try JSONDecoder().decode(Resp.self, from: data).paused_until
    }

    public func resume() async throws {
        _ = try await sendRequest(["op": "resume"], timeout: 3.0)
    }

    public func notifyNow(sid: String) async throws {
        _ = try await sendRequest(["op": "notify_now", "sid": sid], timeout: 22.0)
    }

    public func logbook(date: String) async throws -> [LogbookEntry] {
        let data = try await sendRequest(["op": "logbook", "date": date], timeout: 5.0)
        struct Resp: Decodable { let entries: [LogbookEntry] }
        return try JSONDecoder().decode(Resp.self, from: data).entries
    }

    public func logbookRange(from: String, to: String) async throws -> [LogbookDayCount] {
        let data = try await sendRequest(["op": "logbook_range", "from": from, "to": to], timeout: 5.0)
        struct Resp: Decodable { let days: [LogbookDayCount] }
        return try JSONDecoder().decode(Resp.self, from: data).days
    }

    public func logbookSearch(query: String, days: Int = 30) async throws -> [LogbookEntry] {
        let data = try await sendRequest(["op": "logbook_search", "q": query, "days": days], timeout: 5.0)
        struct Resp: Decodable { let entries: [LogbookEntry] }
        return try JSONDecoder().decode(Resp.self, from: data).entries
    }

    public func logbookPath(date: String) async throws -> (path: String, exists: Bool) {
        let data = try await sendRequest(["op": "logbook_path", "date": date], timeout: 3.0)
        struct Resp: Decodable { let path: String; let exists: Bool }
        let r = try JSONDecoder().decode(Resp.self, from: data)
        return (r.path, r.exists)
    }

    public func history(sid: String) async throws -> [HistorySegment] {
        let data = try await sendRequest(["op": "history", "sid": sid], timeout: 5.0)
        struct Resp: Decodable { let segments: [HistorySegment] }
        return try JSONDecoder().decode(Resp.self, from: data).segments
    }

    public func transcriptTail(sid: String, turns: Int = 10) async throws -> [TranscriptTurn] {
        let data = try await sendRequest(["op": "transcript_tail", "sid": sid, "turns": turns], timeout: 5.0)
        struct Resp: Decodable { let turns: [TranscriptTurn] }
        return try JSONDecoder().decode(Resp.self, from: data).turns
    }

    public func doctor() async throws -> [DoctorCheck] {
        let data = try await sendRequest(["op": "doctor"], timeout: 12.0)
        struct Resp: Decodable { let checks: [DoctorCheck] }
        return try JSONDecoder().decode(Resp.self, from: data).checks
    }

    public func ack(notificationID: String) async throws {
        _ = try await sendRequest(["op": "ack", "notification_id": notificationID], timeout: 3.0)
    }

    public func configList() async throws -> [SettingItem] {
        let data = try await sendRequest(["op": "config_list"], timeout: 5.0)
        struct Resp: Decodable { let settings: [SettingItem] }
        return try JSONDecoder().decode(Resp.self, from: data).settings
    }

    public func configSet(key: String, value: String) async throws -> String {
        let data = try await sendRequest(["op": "config_set", "key": key, "value": value], timeout: 5.0)
        struct Resp: Decodable { let value: String }
        return try JSONDecoder().decode(Resp.self, from: data).value
    }

    public func configReset(key: String) async throws -> String {
        let data = try await sendRequest(["op": "config_reset", "key": key], timeout: 5.0)
        struct Resp: Decodable { let value: String }
        return try JSONDecoder().decode(Resp.self, from: data).value
    }

    public func rulesGet() async throws -> [FolderRule] {
        let data = try await sendRequest(["op": "rules_get"], timeout: 5.0)
        struct Resp: Decodable { let rules: [FolderRule] }
        return try JSONDecoder().decode(Resp.self, from: data).rules
    }

    public func rulesSet(rules: [FolderRule]) async throws {
        let encoded = rules.map { rule -> [String: Any] in
            var obj: [String: Any] = ["folder": rule.folder, "when": rule.when]
            if !rule.channels.isEmpty {
                obj["channels"] = rule.channels
            }
            return obj
        }
        _ = try await sendRequest(["op": "rules_set", "rules": encoded], timeout: 5.0)
    }

    public func testNotify(channel: String) async throws {
        _ = try await sendRequest(["op": "test_notify", "channel": channel], timeout: 22.0)
    }

    public func dataStats() async throws -> DataStats {
        let data = try await sendRequest(["op": "data_stats"], timeout: 5.0)
        return try JSONDecoder().decode(DataStats.self, from: data)
    }

    private func sendRequest(_ fields: [String: Any], timeout: TimeInterval) async throws -> Data {
        var payload = fields
        payload["id"] = allocID()
        let encoded = try JSONSerialization.data(withJSONObject: payload, options: [])
        guard encoded.count <= Self.requestLineMax else {
            throw AgentClientError.requestTooLarge
        }
        var line = encoded
        line.append(0x0A)
        let requestLine = line
        let path = socketURL.path
        return try await withCheckedThrowingContinuation { cont in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    let result = try Self.syncExchange(path: path, line: requestLine, timeout: timeout)
                    cont.resume(returning: result)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
    }

    private static func syncExchange(path: String, line: Data, timeout: TimeInterval) throws -> Data {
        let deadline = Date().addingTimeInterval(timeout)
        let fd = try connectSocket(path: path, deadline: deadline)
        defer { Darwin.close(fd) }
        try writeAll(fd: fd, data: line, deadline: deadline)
        var buffer = Data()
        guard let replyData = try readLine(fd: fd, buffer: &buffer, deadline: deadline) else {
            throw AgentClientError.invalidResponse
        }
        return try unwrapReply(replyData)
    }

    private static func unwrapReply(_ data: Data) throws -> Data {
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let ok = obj["ok"] as? Bool else {
            throw AgentClientError.invalidResponse
        }
        if !ok {
            let code = obj["error"] as? String ?? "failed"
            let msg = obj["message"] as? String
            throw AgentClientError.serverError(code: code, message: msg)
        }
        return data
    }

    public func startSubscription(onEvent: @escaping @Sendable (AgentEvent) -> Void) {
        lock.lock()
        subStop = false
        if subThread != nil {
            lock.unlock()
            return
        }
        let thread = Thread { [weak self] in
            self?.subscriptionLoop(onEvent: onEvent)
        }
        thread.name = "watchkeeper.agent.subscribe"
        subThread = thread
        lock.unlock()
        thread.start()
    }

    public func stopSubscription() {
        lock.lock()
        subStop = true
        subThread = nil
        lock.unlock()
    }

    private func shouldStop() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return subStop
    }

    private func subscriptionLoop(onEvent: @escaping @Sendable (AgentEvent) -> Void) {
        var backoff: TimeInterval = 0.5
        while !shouldStop() {
            do {
                let deadline = Date().addingTimeInterval(3.0)
                let fd = try Self.connectSocket(path: socketURL.path, deadline: deadline)
                defer { Darwin.close(fd) }

                let req: [String: Any] = ["op": "subscribe", "id": allocID()]
                var line = try JSONSerialization.data(withJSONObject: req)
                line.append(0x0A)
                try Self.writeAll(fd: fd, data: line, deadline: Date().addingTimeInterval(3.0))

                var buffer = Data()
                guard let ack = try Self.readLine(fd: fd, buffer: &buffer, deadline: Date().addingTimeInterval(3.0)) else {
                    throw AgentClientError.invalidResponse
                }
                _ = try Self.unwrapReply(ack)
                onEvent(.connected(true))
                backoff = 0.5

                while !shouldStop() {
                    if let lineData = try Self.readLine(fd: fd, buffer: &buffer, deadline: Date().addingTimeInterval(1.0), allowIdleTimeout: true) {
                        Self.decodeAndEmitEvent(lineData, onEvent: onEvent)
                    }
                }
            } catch {
                onEvent(.connected(false))
                let sleepUntil = Date().addingTimeInterval(backoff)
                while !shouldStop() && Date() < sleepUntil {
                    Thread.sleep(forTimeInterval: 0.1)
                }
                backoff = min(backoff * 2.0, 5.0)
            }
        }
    }

    private static func decodeAndEmitEvent(_ data: Data, onEvent: (AgentEvent) -> Void) {
        guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let kind = obj["event"] as? String else {
            return
        }
        let decoder = JSONDecoder()
        switch kind {
        case "sessions":
            if let raw = obj["sessions"],
               let subData = try? JSONSerialization.data(withJSONObject: raw),
               let sessions = try? decoder.decode([Session].self, from: subData) {
                onEvent(.sessions(sessions))
            }
        case "signals":
            if let raw = obj["signals"],
               let subData = try? JSONSerialization.data(withJSONObject: raw),
               let signals = try? decoder.decode(Signals.self, from: subData) {
                onEvent(.signals(signals))
            }
        case "problems":
            if let raw = obj["problems"],
               let subData = try? JSONSerialization.data(withJSONObject: raw),
               let problems = try? decoder.decode([Problem].self, from: subData) {
                onEvent(.problems(problems))
            }
        case "post_notification":
            if let raw = obj["notification"],
               let subData = try? JSONSerialization.data(withJSONObject: raw),
               let banner = try? decoder.decode(BannerPayload.self, from: subData) {
                onEvent(.postNotification(banner))
            }
        case "dismiss_notification":
            if let id = obj["id"] as? String {
                onEvent(.dismissNotification(id: id))
            }
        default:
            break
        }
    }

    private static func connectSocket(path: String, deadline: Date) throws -> Int32 {
        let bytes = Array(path.utf8)
        guard !bytes.isEmpty, bytes.count <= sockMax, !bytes.contains(0) else {
            throw AgentClientError.socketPathTooLong
        }
        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            throw AgentClientError.connectFailed
        }
        var closed = false
        defer {
            if closed { Darwin.close(fd) }
        }

        _ = Darwin.fcntl(fd, F_SETFD, FD_CLOEXEC)
        let flags = Darwin.fcntl(fd, F_GETFL, 0)
        guard flags >= 0, Darwin.fcntl(fd, F_SETFL, flags | O_NONBLOCK) >= 0 else {
            closed = true
            throw AgentClientError.connectFailed
        }
        var noSigPipe: Int32 = 1
        _ = Darwin.setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &addr.sun_path) { rawPtr in
            rawPtr.initializeMemory(as: UInt8.self, repeating: 0)
            for (i, b) in bytes.enumerated() where i + 1 < rawPtr.count {
                rawPtr[i] = b
            }
        }
        let rc = withUnsafePointer(to: &addr) { ptr -> Int32 in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                Darwin.connect(fd, sa, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        if rc == 0 {
            return fd
        }
        let err = errno
        if err == EINPROGRESS || err == EINTR {
            guard waitReady(fd: fd, events: Int16(POLLOUT), deadline: deadline) else {
                closed = true
                throw AgentClientError.connectFailed
            }
            var soErr: Int32 = 0
            var len = socklen_t(MemoryLayout<Int32>.size)
            if Darwin.getsockopt(fd, SOL_SOCKET, SO_ERROR, &soErr, &len) < 0 || soErr != 0 {
                closed = true
                throw AgentClientError.connectFailed
            }
            return fd
        }
        closed = true
        throw AgentClientError.connectFailed
    }

    private static func waitReady(fd: Int32, events: Int16, deadline: Date) -> Bool {
        while true {
            let left = deadline.timeIntervalSinceNow
            if left <= 0 {
                return false
            }
            let ms = Int32(min(max(left * 1000.0, 1.0), Double(Int32.max)))
            var p = pollfd(fd: fd, events: events, revents: 0)
            let n = Darwin.poll(&p, 1, ms)
            if n > 0 { return true }
            if n < 0 && errno != EINTR { return false }
        }
    }

    private static func writeAll(fd: Int32, data: Data, deadline: Date) throws {
        var offset = 0
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            while offset < data.count {
                let n = Darwin.write(fd, base.advanced(by: offset), data.count - offset)
                if n > 0 {
                    offset += n
                } else if n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR) {
                    guard waitReady(fd: fd, events: Int16(POLLOUT), deadline: deadline) else {
                        throw AgentClientError.timeout
                    }
                } else {
                    throw AgentClientError.connectFailed
                }
            }
        }
    }

    private static func readLine(
        fd: Int32,
        buffer: inout Data,
        deadline: Date,
        allowIdleTimeout: Bool = false
    ) throws -> Data? {
        var scratch = [UInt8](repeating: 0, count: 8192)
        while true {
            if let nl = buffer.firstIndex(of: 0x0A) {
                let line = buffer.subdata(in: 0..<nl)
                buffer.removeSubrange(0...nl)
                guard line.count <= replyLineMax else {
                    throw AgentClientError.invalidResponse
                }
                return line
            }
            guard buffer.count <= replyLineMax else {
                throw AgentClientError.invalidResponse
            }
            if !waitReady(fd: fd, events: Int16(POLLIN), deadline: deadline) {
                if allowIdleTimeout {
                    return nil
                }
                throw AgentClientError.timeout
            }
            let n = Darwin.read(fd, &scratch, scratch.count)
            if n > 0 {
                buffer.append(contentsOf: scratch[0..<n])
            } else if n == 0 {
                throw AgentClientError.connectFailed
            } else if errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR {
                throw AgentClientError.connectFailed
            }
        }
    }
}
