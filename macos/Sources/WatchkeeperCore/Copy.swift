import Foundation

/// Every word the menu bar app shows, in one place (`spec/notifications.md` §5).
/// The words follow `docs/design/menubar/m1`–`m5` and `spec/states-and-data.md`.
public enum Copy {
    public static let appName = "Watchkeeper"

    // MARK: Header and tabs (m2, m4)
    public static let tabSessions = "Sessions"
    public static let tabLogbook = "Logbook"
    public static let settingsLabel = "Settings"
    public static let channelsOff = "Off"

    /// "8 sessions · 3 waiting on you · longest 41m"
    public static func sessionsSubtitle(total: Int, waiting: Int, longest: String?) -> String {
        var parts = [total == 1 ? "1 session" : "\(total) sessions"]
        if waiting > 0 {
            parts.append("\(waiting) waiting on you")
            if let longest {
                parts.append("longest \(longest)")
            }
        }
        return parts.joined(separator: " · ")
    }

    // MARK: Groups (spec §1, m2)
    public static func groupTitle(_ group: Int) -> String {
        switch group {
        case 1: "Needs you"
        case 2: "Done"
        case 3: "Idle"
        default: "Working"
        }
    }

    // MARK: Rows (m2)
    public static func asks(_ question: String) -> String { "Asks: \(question)" }
    public static let wantsToRun = "Wants to run"
    /// Spec §1: a permission prompt whose tool and input are unknown.
    public static let permissionUnknown = "permission?"
    public static func blocked(_ what: String) -> String { "Blocked: \(what)" }
    public static func next(_ what: String) -> String { "Next: \(what)" }
    public static func pings(_ n: Int) -> String { n == 1 ? "1 ping" : "\(n) pings" }
    public static let mutedLabel = "muted"

    // MARK: Actions
    public static let reply = "Reply"
    public static let jumpToTerminal = "Jump to terminal"
    public static let jumpToTerminalInstead = "Jump to the terminal instead"
    public static let copyAttachCommand = "Copy attach command"
    public static let copyResumeCommand = "Copy resume command"
    public static let mutePings = "Mute pings"
    public static let unmutePings = "Unmute pings"
    public static let details = "Details"
    public static let openFolderInFinder = "Open folder in Finder"
    public static func moreActions(_ folder: String) -> String { "More actions for \(folder)" }

    // MARK: Footer (m2)
    public static func nextPing(_ clock: String, _ folder: String) -> String { "Next ping \(clock) · \(folder)" }
    public static let pauseOneHour = "Pause 1 hour"
    public static let openInTerminal = "Open in Terminal"
    public static func opensThisMenu(_ shortcut: String) -> String { "\(shortcut) opens this menu" }
    public static let showingMostUrgent = "Showing the most urgent sessions"

    // MARK: Session detail (m3)
    public static let backToSessions = "Sessions"
    public static let chipPermission = "Permission"
    public static func chip(_ word: String, _ age: String) -> String { "\(word) · \(age)" }
    public static func stateWord(_ state: SessionState) -> String {
        switch state {
        case .needsYou: "Needs you"
        case .blocked: "Blocked"
        case .done: "Done"
        case .idle: "Idle"
        case .working: "Working"
        }
    }
    public static let claudeAsked = "Claude asked"
    public static let lastReply = "Last reply"
    public static func cardLabel(_ label: String, clock: String?) -> String {
        clock.map { "\(label) · \($0)" } ?? label
    }
    public static let claudeWantsToRun = "Claude wants to run"
    public static func inFolder(_ folder: String) -> String { "in \(folder)" }
    public static let whyFromLastReply = "Why, from the last reply"
    public static let pingsLabel = "Pings"
    public static func pingStep(_ minutes: Int) -> String { "\(minutes)m" }
    public static func pingSent(_ minutes: Int) -> String { "✓ \(minutes)m" }
    public static func pingAt(_ clock: String) -> String { "at \(clock)" }
    public static func pingSentMeta(_ clock: String, _ channels: [String]) -> String {
        channels.isEmpty ? clock : "\(clock) · \(channels.joined(separator: ", "))"
    }
    public static func since(_ clock: String) -> String { "Since \(clock)" }
    public static func historyWord(_ state: String) -> String {
        switch state {
        case "needs-you": "Waiting on you"
        case "blocked": "Blocked"
        case "done": "Done"
        case "idle": "Idle"
        case "working": "Working"
        default: state.capitalized
        }
    }
    public static func channelWord(_ id: String) -> String {
        switch id {
        case "desktop": "Mac"
        case "slack": "Slack"
        default: id
        }
    }

    // MARK: Logbook (m4)
    public static func dayTitle(_ formatted: String, isToday: Bool) -> String {
        isToday ? "Today · \(formatted)" : formatted
    }
    public static let previousDay = "Previous day"
    public static let nextDay = "Next day"
    public static let sessionsPerDay = "Sessions per day, last 14 days"
    /// One logbook bar for VoiceOver: "Fri 4 Dec, 6 sessions".
    public static func barLabel(_ day: String, count n: Int) -> String {
        switch n {
        case 0: "\(day), no sessions"
        case 1: "\(day), 1 session"
        default: "\(day), \(n) sessions"
        }
    }
    public static func sessionsToday(_ n: Int) -> String { n == 1 ? "1 session today" : "\(n) sessions today" }
    public static let summaryGoal = "Goal"
    public static let summaryDone = "Done"
    public static let summaryNext = "Next"
    public static let summaryBlocked = "Blocked"
    public static func summaryWrittenBy(_ model: String) -> String { "Summary written by \(model)" }
    public static let entryDone = "Done"
    public static let stillOpen = "still open"
    public static let resumeInNewTab = "Resume in new tab"
    public static let openTodaysFile = "Open today's file"
    public static let openThisDaysFile = "Open this day's file"
    public static func searchDays(_ shortcut: String) -> String { "Search 30 days \(shortcut)" }
    public static let searchPlaceholder = "Search the last 30 days"
    public static func logbookRule(_ minutes: Int) -> String {
        "A session gets an entry when it ends or sits idle for \(Format.duration(minutes: minutes))."
    }
    public static let noEntries = "No entries for this day."
    public static let noResults = "Nothing found in the last 30 days."

    // MARK: Edge states (m5)
    public static let nothingRunningTitle = "No Claude Code sessions running"
    public static let nothingRunningStart = "Start"
    public static let nothingRunningCommand = "claude"
    public static let nothingRunningRest = "in any folder. It shows up here within a few seconds."
    public static func closedToday(_ n: Int) -> String { "\(n) closed today" }
    public static func pausedUntil(_ clock: String) -> String { "Paused until \(clock)" }
    public static func noPingsFor(_ duration: String) -> String { "No pings for the next \(duration)" }
    public static let resume = "Resume"
    public static func afterPingsToday(_ n: Int) -> String { "After \(n) pings today" }
    public static let dailyLimitTitle = "Daily limit reached"
    /// The design says "Raise the limit in Settings."; until the settings window (M5) the card
    /// gives the command instead.
    public static let dailyLimitDetail = "Pings start again tomorrow. Raise the limit with watchkeeper config set notify_daily_max <number>."
    public static func quietUntil(_ clock: String) -> String { "Quiet until \(clock)" }
    public static func quietCatchup(_ folders: [String], _ clock: String) -> String? {
        switch folders.count {
        case 0: return nil
        case 1: return "\(folders[0]) will get one message at \(clock) if it is still waiting."
        default:
            let list = folders.dropLast().joined(separator: ", ") + " and " + (folders.last ?? "")
            return "\(list) will each get one message at \(clock) if they are still waiting."
        }
    }
    public static let notifyMeAnyway = "Notify me anyway"
    public static let changeHours = "Change hours"
    public static let copyCommand = "Copy command"
    public static let runChecks = "Run checks"
    public static let tryAgain = "Try again"
    public static let connectSlackAgain = "Connect Slack again"
    public static let agentDownTitle = "The watchkeeper agent is not running"
    public static let agentDownDetail = "Sessions show up again once it starts. Run the installer again, or start it with the command."
    public static let agentKickstart = "launchctl kickstart gui/$(id -u)/io.github.nomad06.watchkeeper"

    // MARK: Settings notice (no settings window until M5)
    public static let settingsNoticeTitle = "Settings"
    public static let settingsNoticeDetail = "There is no settings window yet. In a terminal, watchkeeper config list shows every setting; change one with:"
    public static let settingsNoticeCommand = "watchkeeper config set <key> <value>"
    public static let quietNoticeTitle = "Quiet hours"
    public static let quietNoticeDetail = "Change them in a terminal, for example to 22:00–08:00:"
    public static let quietNoticeCommand = "watchkeeper config set quiet_hours 22-8"
    public static let slackNoticeTitle = "Connect Slack again"
    public static let slackNoticeDetail = "Run the notification setup in a terminal:"
    public static let slackNoticeCommand =
        "curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --notifications"
    public static let close = "Close"

    // MARK: Right-click menu (m1 caption)
    public static let menuPauseOneHour = "Pause 1 hour"
    public static let menuResumePings = "Resume pings"
    public static let menuOpenInTerminal = "Open in Terminal"
    public static let menuSettings = "Settings…"
    public static let menuStartAtLogin = "Start at login"
    public static let menuQuit = "Quit Watchkeeper"

    // MARK: Toasts
    public static func copied(_ what: String) -> String { "Copied: \(what)" }
    public static let copiedResume = "Copied the resume command"
    public static let copiedCommand = "Copied the command"
    public static func attachCopied(_ cmd: String) -> String { "Copied the attach command: \(cmd)" }
    public static func broughtToFront(_ app: String?) -> String { "Brought \(app ?? "the terminal") to the front" }
    public static let jumpDenied = "Allow Automation in System Settings › Privacy & Security › Automation"
    public static let jumpDetached = "No tmux client is attached"
    public static let jumpGone = "That session is no longer open"
    public static let jumpFailed = "Couldn't switch to the terminal"
    public static let agentUnreachable = "Couldn't reach the watchkeeper agent"
    public static let muteFailed = "Couldn't change mute"
    public static let pauseFailed = "Couldn't pause pings"
    public static let resumeFailed = "Couldn't resume pings"
    public static let refreshFailed = "Couldn't refresh sessions"
    public static let checksFailed = "Couldn't run the checks"
    public static let checksDone = "Checks done"
    public static func notifySent(_ folder: String) -> String { "Message sent for \(folder)" }
    public static func notifyError(_ code: String, folder: String) -> String {
        switch code {
        case "not_waiting": "\(folder) isn't waiting anymore"
        case "muted": "\(folder) is muted"
        case "rule": "A folder rule keeps \(folder) quiet"
        case "paused": "Pings are paused"
        case "daily_cap": "Daily limit reached"
        default: "Couldn't send the message"
        }
    }
    public static let resumeTabRunning = "That session is already running"
    public static let resumeTabFailed = "Couldn't resume in a new tab"
    public static let noLogbookFile = "No logbook file for this day"
    public static let logbookFileFailed = "Couldn't open the logbook file"
    public static let terminalNotFound = "Couldn't open the terminal app"
    public static let loginItemOn = "Watchkeeper starts at login"
    public static let loginItemOff = "Watchkeeper no longer starts at login"
    public static let loginItemFailed = "Couldn't change the login item. Move Watchkeeper.app to Applications first."
}
