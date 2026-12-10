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

/// What the panel draws (`m2`–`m5`), decided by the model so the rules can be tested.
public enum PanelScreen: Sendable, Equatable {
    case agentDown
    case nothingRunning
    case sessions
    case detail(sid: String)
    case logbook
}

/// A key the panel handles, already mapped from the keyboard event.
public enum PanelKey: Sendable, Equatable {
    case up, down, left, right
    case enter, space, escape
    case sessionsTab, logbookTab, search, settings
}

public enum KeyResult: Sendable, Equatable {
    case handled
    case ignored
    case closePanel
}

@MainActor
public final class AppModel: ObservableObject {
    @Published public var snapshot: Snapshot
    @Published public var truncated: Bool
    @Published public var now: Int64
    @Published public var agentReachable: Bool
    @Published public var route: PanelRoute = .sessions
    @Published public var selectedSessionID: String?
    @Published public var toast: String?
    @Published public var notice: SettingsNotice?

    // Session detail
    @Published public var detailHistory: [HistorySegment] = []

    // Logbook
    @Published public var logbookDate: String
    @Published public var logbookEntries: [LogbookEntry] = []
    @Published public var logbookDays14: [LogbookDayCount] = []
    @Published public var selectedLogbookID: String?
    @Published public var canResumeInNewTab: Bool = false
    @Published public var searchOpen: Bool = false
    @Published public var searchQuery: String = ""
    @Published public var searchResults: [LogbookEntry] = []
    @Published public var todayClosedCount: Int = 0
    /// `logbook_after` (settings.md), read from the agent; 60 until it answers.
    @Published public var logbookAfterMinutes: Int = 60

    /// The panel asks to close (after a jump), or to open (to show a notice or an error from the
    /// right-click menu, which has no panel of its own).
    public var onRequestClose: (() -> Void)?
    public var onRequestOpen: (() -> Void)?
    /// Settings… (right-click, the sliders button, ⌘,): the app opens the settings window (`n1`),
    /// on the given section, or where it was when nil.
    public var onOpenSettings: ((SettingsSection?) -> Void)?
    public var onPostNotification: ((BannerPayload) -> Void)?
    public var onWithdrawNotification: ((String) -> Void)?

    public let timeZone: TimeZone
    private let client: (any AgentTransport)?
    private let pasteboard: Pasteboard
    private let system: SystemActions
    private let clock: () -> Int64
    private var clockTimer: Timer?

    public init(
        client: (any AgentTransport)? = nil,
        pasteboard: Pasteboard,
        system: SystemActions,
        snapshot: Snapshot = .empty,
        truncated: Bool = false,
        now: Int64? = nil,
        agentReachable: Bool = true,
        timeZone: TimeZone = .current,
        clock: @escaping () -> Int64 = { Int64(Date().timeIntervalSince1970) }
    ) {
        self.client = client
        self.pasteboard = pasteboard
        self.system = system
        self.clock = clock
        self.snapshot = snapshot
        self.truncated = truncated
        let start = now ?? clock()
        self.now = start
        self.agentReachable = agentReachable
        self.timeZone = timeZone
        self.logbookDate = Format.dayString(epoch: start, timeZone: timeZone)
        self.selectedSessionID = snapshot.sessions.first?.sid
    }

    // MARK: Derived

    public var todayString: String {
        Format.dayString(epoch: now, timeZone: timeZone)
    }

    public var waitingCount: Int {
        Presentation.waitingCount(snapshot.sessions)
    }

    public var isPaused: Bool {
        (snapshot.signals.pausedUntil ?? 0) > now
    }

    /// The session groups; none while the agent is down, since the last list may be stale and
    /// its controls would need the agent (rule 3).
    public var groups: [SessionGroup] {
        guard agentReachable else { return [] }
        return Presentation.groups(snapshot.sessions, now: now)
    }

    public var cards: [PanelCard] {
        Presentation.cards(
            snapshot: snapshot,
            now: now,
            agentReachable: agentReachable,
            notice: notice,
            timeZone: timeZone
        )
    }

    public var hasErrorProblem: Bool {
        !agentReachable || snapshot.problems.contains(where: \.isError)
    }

    /// `m5` "nothing running": no session, and nothing that needs fixing.
    public var isNothingRunning: Bool {
        snapshot.sessions.isEmpty && !hasErrorProblem
    }

    /// What the panel shows: while the agent is down, only the agent-down card, whatever the
    /// route (no stale rows, no session detail, no logbook).
    public var screen: PanelScreen {
        if !agentReachable { return .agentDown }
        switch route {
        case .detail(let sid):
            return session(sid) == nil ? sessionsScreen : .detail(sid: sid)
        case .logbook:
            return .logbook
        case .sessions:
            return sessionsScreen
        }
    }

    private var sessionsScreen: PanelScreen {
        isNothingRunning ? .nothingRunning : .sessions
    }

    public var activeTab: PanelTab {
        if case .logbook = route { return .logbook }
        return .sessions
    }

    public func session(_ sid: String) -> Session? {
        snapshot.sessions.first { $0.sid == sid }
    }

    // MARK: Agent

    public func start() {
        guard let client else { return }
        client.startSubscription { [weak self] event in
            Task { @MainActor [weak self] in
                self?.apply(event)
            }
        }
        Task {
            await loadSnapshot()
            await loadLogbookAfter()
            await loadLogbook(date: todayString)
        }
        clockTimer?.invalidate()
        clockTimer = Timer.scheduledTimer(withTimeInterval: 15.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.now = self.clock()
            }
        }
    }

    public func stop() {
        clockTimer?.invalidate()
        clockTimer = nil
        client?.stopSubscription()
    }

    public func apply(_ event: AgentEvent) {
        now = clock()
        switch event {
        case .connected(let ok):
            agentReachable = ok
        case .sessions(let sessions, let cut):
            agentReachable = true
            truncated = cut
            snapshot = Snapshot(sessions: sessions, signals: snapshot.signals, problems: snapshot.problems, truncated: cut)
            if selectedSessionID == nil || session(selectedSessionID ?? "") == nil {
                selectedSessionID = sessions.first?.sid
            }
        case .signals(let signals):
            agentReachable = true
            snapshot = Snapshot(sessions: snapshot.sessions, signals: signals, problems: snapshot.problems, truncated: snapshot.truncated)
        case .problems(let problems):
            agentReachable = true
            snapshot = Snapshot(sessions: snapshot.sessions, signals: snapshot.signals, problems: problems, truncated: snapshot.truncated)
        case .postNotification(let banner):
            agentReachable = true
            onPostNotification?(banner)
        case .withdrawNotification(let id):
            agentReachable = true
            onWithdrawNotification?(id)
        }
    }

    /// True when the agent had already fallen back: the banner must go.
    public func ackNotification(id: String) async -> Bool {
        (try? await client?.ack(notificationID: id)) ?? false
    }

    public func openPanelTab(_ tab: PanelTab) {
        switchTab(tab)
    }

    public func loadSnapshot() async {
        guard let client else { return }
        do {
            let snap = try await client.snapshot()
            now = clock()
            snapshot = snap
            truncated = snap.truncated ?? false
            agentReachable = true
            if selectedSessionID == nil || session(selectedSessionID ?? "") == nil {
                selectedSessionID = snap.sessions.first?.sid
            }
        } catch {
            agentReachable = false
        }
    }

    func loadLogbookAfter() async {
        guard let client, let v = try? await client.configGet(key: "logbook_after"), let n = Int(v), n > 0 else { return }
        logbookAfterMinutes = n
    }

    public func refreshNow() async {
        guard let client else { return }
        do {
            try await client.refresh()
            await loadSnapshot()
        } catch {
            showToast(Copy.refreshFailed)
        }
    }

    /// "Run checks" on a needs-fixing card: the doctor's checks, then a fresh list.
    public func runChecks() async {
        guard let client else { return }
        do {
            _ = try await client.doctor()
            try await client.refresh()
            await loadSnapshot()
            showToast(Copy.checksDone)
        } catch {
            showToast(Copy.checksFailed)
        }
    }

    /// "Try again" while the agent can't be reached.
    public func reconnect() async {
        await loadSnapshot()
        if !agentReachable {
            showToast(Copy.agentUnreachable)
        }
    }

    // MARK: Navigation

    public func openDetail(sid: String) {
        selectedSessionID = sid
        route = .detail(sid: sid)
        detailHistory = []
        guard let client else { return }
        Task {
            let segs = (try? await client.history(sid: sid)) ?? []
            if case .detail(let current) = route, current == sid {
                detailHistory = segs
            }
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

    /// The settings window loads and saves through the agent, so it is offered only while the
    /// agent answers (rule 3): right-click Settings…, the sliders button, ⌘, and Change hours.
    public var canOpenSettings: Bool {
        agentReachable
    }

    /// Settings…: the settings window (`n1`), opened by the app; nothing while the agent is down.
    public func openSettings(_ section: SettingsSection? = nil) {
        guard canOpenSettings else { return }
        onOpenSettings?(section)
    }

    /// "Change hours" (`m5` quiet hours): the settings window's Notifications section, where the
    /// quiet hours are.
    public func changeQuietHours() {
        openSettings(.notifications)
    }

    public func showNotice(_ n: SettingsNotice) {
        notice = n
        route = .sessions
    }

    public func dismissNotice() {
        notice = nil
    }

    // MARK: Session actions

    public func perform(_ action: RowAction, on s: Session) {
        switch action {
        case .jump: Task { await jump(sid: s.sid) }
        case .copyAttach: copyAttach(s)
        case .details, .more: openDetail(sid: s.sid)
        case .mute(let muted): Task { await setMute(sid: s.sid, on: !muted) }
        }
    }

    public func perform(_ action: MoreAction, on s: Session) {
        switch action {
        case .copyAttach: copyAttach(s)
        case .copyResume: Task { await copyResume(s) }
        case .mute(let muted): Task { await setMute(sid: s.sid, on: !muted) }
        case .openFolder: system.revealInFinder(s.cwd)
        }
    }

    public func perform(_ action: DetailAction, on s: Session) {
        switch action {
        case .jump: Task { await jump(sid: s.sid) }
        case .copyAttach: copyAttach(s)
        case .copyResume: Task { await copyResume(s) }
        case .mute(let muted): Task { await setMute(sid: s.sid, on: !muted) }
        }
    }

    public func jump(sid: String) async {
        guard let client else { return }
        do {
            let resp = try await client.jump(sid: sid)
            guard resp.method == "fallback" else {
                onRequestClose?()
                return
            }
            if let cmd = resp.command {
                if resp.copied != true {
                    pasteboard.copy(cmd)
                }
                showToast(Copy.attachCopied(cmd))
            } else {
                showToast(Copy.broughtToFront(resp.app))
            }
        } catch AgentClientError.serverError(let code, _) {
            switch code {
            case "denied": showToast(Copy.jumpDenied)
            case "detached": showToast(Copy.jumpDetached)
            case "gone": showToast(Copy.jumpGone)
            default: showToast(Copy.jumpFailed)
            }
        } catch {
            showToast(Copy.agentUnreachable)
        }
    }

    /// Only offered when `short` is known (rule 3), so there is always a command to copy.
    public func copyAttach(_ s: Session) {
        guard let cmd = s.attachCommand else { return }
        pasteboard.copy(cmd)
        showToast(Copy.copied(cmd))
    }

    public func copyResume(_ s: Session) async {
        let cmd = (try? await client?.resumeCommand(sid: s.sid)) ?? s.resumeCommand
        pasteboard.copy(cmd)
        showToast(Copy.copiedResume)
    }

    public func copyCommand(_ text: String) {
        pasteboard.copy(text)
        showToast(Copy.copiedCommand)
    }

    public func setMute(sid: String, on: Bool) async {
        guard let client else { return }
        do {
            try await client.mute(sid: sid, on: on)
            await loadSnapshot()
        } catch {
            showToast(Copy.muteFailed)
        }
    }

    public func pauseOneHour() async {
        guard let client else { return }
        do {
            _ = try await client.pause(minutes: 60)
            await loadSnapshot()
        } catch {
            showToast(Copy.pauseFailed)
            onRequestOpen?()
        }
    }

    public func resumePings() async {
        guard let client else { return }
        do {
            try await client.resume()
            await loadSnapshot()
        } catch {
            showToast(Copy.resumeFailed)
            onRequestOpen?()
        }
    }

    /// "Notify me anyway" (m5 quiet hours): `notify_now` for each catch-up session that would be
    /// sent. The agent answers the same for "sent now" and "already sent", so the toast says only
    /// that a message went out. One toast holds a line per session, so no result is lost.
    public func notifyAnyway() async {
        guard let client else { return }
        var lines: [String] = []
        for s in Presentation.notifyAnywayTargets(snapshot: snapshot, now: now) {
            let folder = Format.clean(s.folder)
            do {
                try await client.notifyNow(sid: s.sid)
                lines.append(Copy.notifySent(folder))
            } catch AgentClientError.serverError(let code, _) {
                lines.append(Copy.notifyError(code, folder: folder))
            } catch {
                lines.append(Copy.agentUnreachable)
            }
        }
        if !lines.isEmpty {
            showToast(lines.joined(separator: "\n"))
        }
        await loadSnapshot()
    }

    /// "Open in Terminal": the terminal of the most recently started session, else Terminal.
    public func openInTerminal() {
        let recent = snapshot.sessions.max { ($0.startedAt ?? $0.since ?? 0) < ($1.startedAt ?? $1.since ?? 0) }
        if system.openTerminal(program: recent?.terminal?.program) {
            onRequestClose?()
        } else {
            showToast(Copy.terminalNotFound)
        }
    }

    // MARK: Logbook

    public var logbookList: [LogbookEntry] {
        searchOpen && !searchQuery.trimmingCharacters(in: .whitespaces).isEmpty ? searchResults : logbookEntries
    }

    public var selectedLogbookEntry: LogbookEntry? {
        logbookList.first { $0.id == selectedLogbookID }
    }

    public func loadLogbook(date: String) async {
        logbookDate = date
        guard let client else { return }
        let from = Format.shiftDay(dateString: todayString, byDays: -13, timeZone: timeZone)
        let entries = (try? await client.logbook(date: date)) ?? []
        let days = (try? await client.logbookRange(from: from, to: todayString)) ?? []
        logbookEntries = entries
        logbookDays14 = days
        if date == todayString {
            todayClosedCount = entries.count
        } else {
            todayClosedCount = days.first { $0.date == todayString }?.entries ?? todayClosedCount
        }
        let keep = selectedLogbookID.flatMap { id in entries.first { $0.id == id } }
        if let e = keep ?? entries.first {
            await selectLogbookEntry(e)
        } else {
            selectedLogbookID = nil
            canResumeInNewTab = false
        }
    }

    public func shiftLogbookDay(_ delta: Int) async {
        let target = Format.shiftDay(dateString: logbookDate, byDays: delta, timeZone: timeZone)
        guard target <= todayString else { return }
        selectedLogbookID = nil
        await loadLogbook(date: target)
    }

    public func selectLogbookEntry(_ e: LogbookEntry) async {
        selectedLogbookID = e.id
        canResumeInNewTab = false
        guard let client, let resp = try? await client.openInNewTab(sid: e.sid, check: true) else { return }
        if selectedLogbookID == e.id {
            canResumeInNewTab = resp.ok && resp.method != nil
        }
    }

    public func resumeInNewTab(_ e: LogbookEntry) async {
        guard let client else { return }
        do {
            let resp = try await client.openInNewTab(sid: e.sid, check: false)
            if resp.ok {
                onRequestClose?()
            } else {
                showToast(Copy.resumeTabFailed)
            }
        } catch AgentClientError.serverError(let code, _) where code == "running" {
            showToast(Copy.resumeTabRunning)
        } catch {
            showToast(Copy.resumeTabFailed)
        }
    }

    public func copyLogbookResume(_ e: LogbookEntry) {
        pasteboard.copy(e.resumeCmd)
        showToast(Copy.copiedResume)
    }

    /// Opens the file of the selected entry's own day (a search hit can be from another day),
    /// else the shown day's.
    public func openLogbookFile() async {
        guard let client else { return }
        let date = selectedLogbookEntry?.day(timeZone: timeZone) ?? logbookDate
        do {
            let info = try await client.logbookPath(date: date)
            if info.exists, system.openFile(URL(fileURLWithPath: info.path)) {
                return
            }
            showToast(info.exists ? Copy.logbookFileFailed : Copy.noLogbookFile)
        } catch {
            showToast(Copy.logbookFileFailed)
        }
    }

    public func toggleSearch() {
        searchOpen.toggle()
        if !searchOpen {
            searchQuery = ""
            searchResults = []
        }
    }

    public func performLogbookSearch() async {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty, let client else {
            searchResults = []
            return
        }
        searchResults = (try? await client.logbookSearch(query: q, days: 30)) ?? []
    }

    // MARK: Keyboard

    /// Every key the panel handles (`m2`–`m5`). The panel maps events to `PanelKey` and closes
    /// itself on `.closePanel`.
    public func handle(_ key: PanelKey) -> KeyResult {
        // Agent down: the panel shows only the agent-down card, so only Esc works (the settings
        // window needs the agent too).
        if !agentReachable {
            switch key {
            case .escape:
                if notice != nil {
                    notice = nil
                    return .handled
                }
                return .closePanel
            default:
                return .ignored
            }
        }
        switch key {
        case .sessionsTab:
            switchTab(.sessions)
            return .handled
        case .logbookTab:
            switchTab(.logbook)
            return .handled
        case .settings:
            openSettings()
            return .handled
        case .search:
            if activeTab != .logbook { switchTab(.logbook) }
            toggleSearch()
            return .handled
        case .escape:
            if case .detail = route {
                route = .sessions
                return .handled
            }
            if route == .logbook {
                // The Logbook shows no notice: Esc closes the search, then the panel.
                if searchOpen {
                    toggleSearch()
                    return .handled
                }
                return .closePanel
            }
            if notice != nil {
                notice = nil
                return .handled
            }
            return .closePanel
        case .up, .down:
            moveSelection(delta: key == .up ? -1 : 1)
            return .handled
        case .left, .right:
            guard route == .logbook else { return .ignored }
            Task { await shiftLogbookDay(key == .left ? -1 : 1) }
            return .handled
        case .enter:
            return activateSelected() ? .handled : .ignored
        case .space:
            guard route == .sessions, let sid = selectedSessionID, session(sid) != nil else { return .ignored }
            openDetail(sid: sid)
            return .handled
        }
    }

    public func moveSelection(delta: Int) {
        switch route {
        case .sessions:
            let sids = groups.flatMap(\.rows).map(\.id)
            guard !sids.isEmpty else { return }
            guard let cur = selectedSessionID, let i = sids.firstIndex(of: cur) else {
                selectedSessionID = sids.first
                return
            }
            selectedSessionID = sids[max(0, min(sids.count - 1, i + delta))]
        case .logbook:
            let list = logbookList
            guard !list.isEmpty else { return }
            let i = list.firstIndex { $0.id == selectedLogbookID }.map { $0 + delta } ?? 0
            let e = list[max(0, min(list.count - 1, i))]
            Task { await selectLogbookEntry(e) }
        case .detail:
            break
        }
    }

    /// ↵: the selected row's first action; in detail its first button; in the logbook, resume.
    @discardableResult
    public func activateSelected() -> Bool {
        switch route {
        case .sessions:
            guard let sid = selectedSessionID, let s = session(sid) else { return false }
            if let a = Presentation.primaryAction(s) {
                perform(a, on: s)
            } else {
                openDetail(sid: sid)
            }
            return true
        case .detail(let sid):
            guard let s = session(sid) else { return false }
            guard let a = Presentation.detail(s, now: now, timeZone: timeZone).permissionAction else { return false }
            perform(a, on: s)
            return true
        case .logbook:
            guard let e = selectedLogbookEntry else { return false }
            if canResumeInNewTab {
                Task { await resumeInNewTab(e) }
            } else {
                copyLogbookResume(e)
            }
            return true
        }
    }

    // MARK: Toast

    public func showToast(_ message: String) {
        toast = message
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            if self?.toast == message {
                self?.toast = nil
            }
        }
    }
}
