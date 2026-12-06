import AppKit
import Combine
import Foundation

public enum PanelTab: String, Sendable, Equatable {
    case sessions
    case logbook
}

public enum PanelRoute: Sendable, Equatable {
    case sessions
    case detail(sid: String)
    case logbook
}

@MainActor
public final class AppModel: ObservableObject {
    @Published public var snapshot: Snapshot
    @Published public var now: Int64
    @Published public var agentReachable: Bool
    @Published public var route: PanelRoute = .sessions
    @Published public var selectedSessionID: String?
    @Published public var toast: String?

    // Detail screen state
    @Published public var detailHistory: [HistorySegment] = []
    @Published public var detailTurns: [TranscriptTurn] = []

    // Logbook screen state
    @Published public var logbookDate: String
    @Published public var logbookEntries: [LogbookEntry] = []
    @Published public var logbookDays14: [LogbookDayCount] = []
    @Published public var selectedLogbookSID: String?
    @Published public var canResumeInNewTab: Bool = false
    @Published public var searchOpen: Bool = false
    @Published public var searchQuery: String = ""
    @Published public var searchResults: [LogbookEntry] = []
    @Published public var todayClosedCount: Int = 0
    @Published public var logbookAfterMinutes: Int = 60

    public var onRequestClose: (() -> Void)?
    public var onOpenSettings: (() -> Void)?
    public var onOpenInTerminal: ((String?) -> Void)?
    public var onPostNotification: ((BannerPayload) -> Void)?
    public var onDismissNotification: ((String) -> Void)?

    public let timeZone: TimeZone
    private let client: (any AgentTransport)?
    private var clockTimer: Timer?

    public init(
        client: (any AgentTransport)? = nil,
        snapshot: Snapshot = .empty,
        now: Int64 = Int64(Date().timeIntervalSince1970),
        agentReachable: Bool = true,
        timeZone: TimeZone = .current
    ) {
        self.client = client
        self.snapshot = snapshot
        self.now = now
        self.agentReachable = agentReachable
        self.timeZone = timeZone
        self.logbookDate = Format.dayString(epoch: now, timeZone: timeZone)
        self.selectedSessionID = snapshot.sessions.first?.sid
    }

    public var todayString: String {
        Format.dayString(epoch: now, timeZone: timeZone)
    }

    public var waitingCount: Int {
        snapshot.sessions.filter { $0.group == 1 }.count
    }

    public var selectedDetailSession: Session? {
        guard case .detail(let sid) = route else { return nil }
        return snapshot.sessions.first(where: { $0.sid == sid })
    }

    public func start() {
        guard let client else { return }
        client.startSubscription { [weak self] event in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.handleEvent(event)
            }
        }
        Task {
            await loadSnapshot()
            await loadLogbook(date: todayString)
        }
        clockTimer?.invalidate()
        clockTimer = Timer.scheduledTimer(withTimeInterval: 15.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.now = Int64(Date().timeIntervalSince1970)
            }
        }
    }

    public func stop() {
        clockTimer?.invalidate()
        clockTimer = nil
        client?.stopSubscription()
    }

    private func handleEvent(_ event: AgentEvent) {
        now = Int64(Date().timeIntervalSince1970)
        switch event {
        case .connected(let ok):
            agentReachable = ok
        case .sessions(let sessions):
            agentReachable = true
            snapshot = Snapshot(
                sessions: sessions,
                signals: snapshot.signals,
                problems: snapshot.problems,
                truncated: snapshot.truncated
            )
            if selectedSessionID == nil || !sessions.contains(where: { $0.sid == selectedSessionID }) {
                selectedSessionID = sessions.first?.sid
            }
        case .signals(let signals):
            agentReachable = true
            snapshot = Snapshot(
                sessions: snapshot.sessions,
                signals: signals,
                problems: snapshot.problems,
                truncated: snapshot.truncated
            )
        case .problems(let problems):
            agentReachable = true
            snapshot = Snapshot(
                sessions: snapshot.sessions,
                signals: snapshot.signals,
                problems: problems,
                truncated: snapshot.truncated
            )
        case .postNotification(let banner):
            agentReachable = true
            onPostNotification?(banner)
        case .dismissNotification(let id):
            agentReachable = true
            onDismissNotification?(id)
        }
    }

    public func ackNotification(id: String) async {
        try? await client?.ack(notificationID: id)
    }

    public func openPanelTab(_ tab: PanelTab) {
        switchTab(tab)
    }

    public func loadSnapshot() async {
        guard let client else { return }
        do {
            let snap = try await client.snapshot()
            now = Int64(Date().timeIntervalSince1970)
            snapshot = snap
            agentReachable = true
            if selectedSessionID == nil {
                selectedSessionID = snap.sessions.first?.sid
            }
        } catch {
            agentReachable = false
        }
    }

    public func refreshNow() async {
        guard let client else { return }
        do {
            try await client.refresh()
            await loadSnapshot()
        } catch {
            showToast("Couldn't refresh sessions")
        }
    }

    public func openDetail(sid: String) {
        selectedSessionID = sid
        route = .detail(sid: sid)
        detailHistory = []
        detailTurns = []
        guard let client else { return }
        Task {
            async let segs = try? client.history(sid: sid)
            async let tail = try? client.transcriptTail(sid: sid, turns: 10)
            detailHistory = await segs ?? []
            detailTurns = await tail ?? []
        }
    }

    public func switchTab(_ tab: PanelTab) {
        switch tab {
        case .sessions:
            route = .sessions
        case .logbook:
            route = .logbook
            Task { await loadLogbook(date: logbookDate) }
        }
    }

    public func jump(sid: String) async {
        guard let client else { return }
        do {
            let resp = try await client.jump(sid: sid)
            if resp.method == "fallback" {
                if let cmd = resp.command {
                    if resp.copied == true {
                        showToast("Copied attach command: \(cmd)")
                    } else {
                        copyToClipboard(cmd)
                        showToast("Attach command copied: \(cmd)")
                    }
                } else {
                    showToast("Brought \(resp.app ?? "terminal") to front")
                }
            } else {
                onRequestClose?()
            }
        } catch AgentClientError.serverError(let code, _) {
            switch code {
            case "denied":
                showToast("Allow Automation in System Settings › Privacy & Security › Automation")
            case "detached":
                showToast("No tmux client attached")
            case "gone":
                showToast("Session is no longer open")
            default:
                showToast("Couldn't switch to terminal")
            }
        } catch {
            showToast("Couldn't reach watchkeeper agent")
        }
    }

    @discardableResult
    public func sendReply(sid: String, text: String, via: String = "app") async -> Bool {
        guard let client else { return false }
        do {
            let method = try await client.reply(sid: sid, text: text, via: via)
            await loadSnapshot()
            showToast("Sent reply via \(method)")
            return true
        } catch AgentClientError.serverError(let code, _) {
            showActionError(code: code, verb: "send reply")
            return false
        } catch {
            showToast("Couldn't reach watchkeeper agent")
            return false
        }
    }

    @discardableResult
    public func answerPermission(
        sid: String,
        choice: String,
        reason: String? = nil,
        via: String = "app"
    ) async -> Bool {
        guard let client else { return false }
        do {
            let method = try await client.answer(sid: sid, choice: choice, reason: reason, via: via)
            await loadSnapshot()
            switch choice {
            case "always_allow":
                showToast("Always allowed via \(method)")
            case "deny":
                showToast("Denied via \(method)")
            default:
                showToast("Allowed once via \(method)")
            }
            return true
        } catch AgentClientError.serverError(let code, _) {
            showActionError(code: code, verb: "send answer")
            return false
        } catch {
            showToast("Couldn't reach watchkeeper agent")
            return false
        }
    }

    private func showActionError(code: String, verb: String) {
        switch code {
        case "denied":
            showToast("Allow Automation in System Settings › Privacy & Security › Automation")
        case "gone":
            showToast("Session is no longer open")
        case "unsupported":
            showToast("Reply is turned off or terminal isn't supported")
        case "bad_request":
            showToast("Reply was empty or too long")
        default:
            showToast("Couldn't \(verb)")
        }
    }

    public func toggleMute(sid: String, currentMuted: Bool) async {
        guard let client else { return }
        do {
            try await client.mute(sid: sid, on: !currentMuted)
            await loadSnapshot()
        } catch {
            showToast("Couldn't update mute")
        }
    }

    public func pauseOneHour() async {
        guard let client else { return }
        do {
            _ = try await client.pause(minutes: 60)
            await loadSnapshot()
        } catch {
            showToast("Couldn't pause pings")
        }
    }

    public func resumePings() async {
        guard let client else { return }
        do {
            try await client.resume()
            await loadSnapshot()
        } catch {
            showToast("Couldn't resume pings")
        }
    }

    public func notifyNow(sid: String) async {
        guard let client else { return }
        do {
            try await client.notifyNow(sid: sid)
            showToast("Notification sent")
            await loadSnapshot()
        } catch {
            showToast("Couldn't send notification")
        }
    }

    public func runDoctorChecks() async {
        guard let client else { return }
        do {
            _ = try await client.doctor()
            try await client.refresh()
            await loadSnapshot()
        } catch {
            showToast("Doctor check failed")
        }
    }

    public func copyAttachCommand(session: Session) async {
        if let cmd = session.attachCommand {
            copyToClipboard(cmd)
            showToast("Copied: \(cmd)")
            return
        }
        guard let client else { return }
        do {
            let cmd = try await client.attachCommand(sid: session.sid)
            copyToClipboard(cmd)
            showToast("Copied: \(cmd)")
        } catch {
            showToast("No attach command available")
        }
    }

    public func copyResumeCommand(session: Session) async {
        if let client, let cmd = try? await client.resumeCommand(sid: session.sid) {
            copyToClipboard(cmd)
            showToast("Copied resume command")
            return
        }
        copyToClipboard(session.resumeCommand)
        showToast("Copied resume command")
    }

    public func copyText(_ text: String, feedback: String) {
        copyToClipboard(text)
        showToast(feedback)
    }

    public func openFolderInFinder(_ path: String) {
        guard !path.isEmpty else { return }
        NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: path)
    }

    public func openInTerminal() {
        let program = snapshot.sessions.first?.terminal?.program
        onOpenInTerminal?(program)
    }

    public func loadLogbook(date: String) async {
        logbookDate = date
        guard let client else { return }
        let fromDate = Format.shiftDay(dateString: todayString, byDays: -13, timeZone: timeZone)
        async let dayEntries = try? client.logbook(date: date)
        async let range = try? client.logbookRange(from: fromDate, to: todayString)
        let entries = await dayEntries ?? []
        let days = await range ?? []
        logbookEntries = entries
        logbookDays14 = days
        if date == todayString {
            todayClosedCount = entries.count
        } else if let todayRow = days.first(where: { $0.date == todayString }) {
            todayClosedCount = todayRow.entries
        }
        if let sel = selectedLogbookSID, entries.contains(where: { $0.sid == sel }) {
            await checkResumeCapability(sid: sel)
        } else if let first = entries.first {
            selectedLogbookSID = first.sid
            await checkResumeCapability(sid: first.sid)
        } else {
            selectedLogbookSID = nil
            canResumeInNewTab = false
        }
    }

    public func selectLogbookEntry(sid: String) async {
        selectedLogbookSID = sid
        await checkResumeCapability(sid: sid)
    }

    private func checkResumeCapability(sid: String) async {
        guard let client else {
            canResumeInNewTab = false
            return
        }
        do {
            let resp = try await client.openInNewTab(sid: sid, check: true)
            canResumeInNewTab = resp.ok && resp.method != nil
        } catch {
            canResumeInNewTab = false
        }
    }

    public func resumeInNewTab(sid: String) async {
        guard let client else { return }
        do {
            let resp = try await client.openInNewTab(sid: sid, check: false)
            if resp.ok {
                onRequestClose?()
            } else {
                showToast("Couldn't resume in new tab")
            }
        } catch AgentClientError.serverError(let code, _) where code == "running" {
            showToast("Session is already running")
        } catch {
            showToast("Couldn't resume in new tab")
        }
    }

    public func openTodayLogbookFile() async {
        guard let client else { return }
        do {
            let info = try await client.logbookPath(date: logbookDate)
            if info.exists {
                NSWorkspace.shared.open(URL(fileURLWithPath: info.path))
            } else {
                showToast("No logbook file for this day")
            }
        } catch {
            showToast("Couldn't open logbook file")
        }
    }

    public func performLogbookSearch() async {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else {
            searchResults = []
            return
        }
        guard let client else { return }
        do {
            searchResults = try await client.logbookSearch(query: q, days: 30)
        } catch {
            searchResults = []
        }
    }

    public func moveSelection(delta: Int) {
        switch route {
        case .sessions:
            let sids = snapshot.sessions.map(\.sid)
            guard !sids.isEmpty else { return }
            if let cur = selectedSessionID, let idx = sids.firstIndex(of: cur) {
                let next = max(0, min(sids.count - 1, idx + delta))
                selectedSessionID = sids[next]
            } else {
                selectedSessionID = sids.first
            }
        case .logbook:
            let list = searchOpen && !searchResults.isEmpty ? searchResults : logbookEntries
            let sids = list.map(\.sid)
            guard !sids.isEmpty else { return }
            if let cur = selectedLogbookSID, let idx = sids.firstIndex(of: cur) {
                let next = max(0, min(sids.count - 1, idx + delta))
                Task { await selectLogbookEntry(sid: sids[next]) }
            } else if let first = sids.first {
                Task { await selectLogbookEntry(sid: first) }
            }
        case .detail:
            break
        }
    }

    public func activateSelected() {
        switch route {
        case .sessions:
            guard let sid = selectedSessionID,
                  let s = snapshot.sessions.first(where: { $0.sid == sid }) else { return }
            if s.capabilities.jump != nil {
                Task { await jump(sid: s.sid) }
            } else {
                openDetail(sid: s.sid)
            }
        case .detail(let sid):
            if let s = snapshot.sessions.first(where: { $0.sid == sid }), s.capabilities.jump != nil {
                Task { await jump(sid: sid) }
            }
        case .logbook:
            if let sid = selectedLogbookSID {
                if canResumeInNewTab {
                    Task { await resumeInNewTab(sid: sid) }
                } else if let entry = logbookEntries.first(where: { $0.sid == sid }) {
                    copyText(entry.resumeCmd, feedback: "Copied resume command")
                }
            }
        }
    }

    private func copyToClipboard(_ text: String) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setString(text, forType: .string)
    }

    public func showToast(_ message: String) {
        toast = message
        Task {
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            if toast == message {
                toast = nil
            }
        }
    }
}
