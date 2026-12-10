import SwiftUI

/// Dark settings window (`n1-notification-settings.html`).
public struct SettingsView: View {
    @ObservedObject public var settings: SettingsModel
    @ObservedObject public var appModel: AppModel
    public var scrollable: Bool

    @State private var addingRule = false
    @State private var editingRuleIndex: Int?
    @State private var ruleFolder = ""
    @State private var ruleWhen = "now"
    @State private var ruleDesktop = false
    @State private var ruleSlack = false

    public init(
        settings: SettingsModel,
        appModel: AppModel,
        scrollable: Bool = true
    ) {
        self.settings = settings
        self.appModel = appModel
        self.scrollable = scrollable
    }

    public var body: some View {
        HStack(spacing: 0) {
            sidebar
            Group {
                if scrollable {
                    ScrollView(.vertical, showsIndicators: true) {
                        detailContent
                    }
                } else {
                    detailContent
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Tokens.Colors.popover)
        }
        .frame(width: 1040)
        .frame(minHeight: 700)
        .background(Tokens.Colors.popover)
        .preferredColorScheme(.dark)
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(SettingsSection.allCases) { sec in
                let active = settings.section == sec
                Button {
                    settings.section = sec
                    if sec == .doctor && settings.doctorChecks.isEmpty {
                        Task { await settings.runDoctor() }
                    }
                } label: {
                    HStack(spacing: 9) {
                        Group {
                            if let glyph = sec.glyph {
                                SettingsGlyphView(
                                    glyph: glyph,
                                    size: 15,
                                    color: active ? Tokens.Colors.accent : Tokens.Colors.textSecondary
                                )
                            } else {
                                Image(systemName: sec.systemImage)
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundColor(active ? Tokens.Colors.accent : Tokens.Colors.textSecondary)
                            }
                        }
                        .frame(width: 18)
                        Text(sec.title)
                            .font(.system(size: Tokens.TypeScale.body, weight: active ? .semibold : .regular))
                            .foregroundColor(active ? Tokens.Colors.text : Tokens.Colors.textSecondary)
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .frame(height: Tokens.Sizes.buttonHeightMd)
                    .background(active ? Tokens.Colors.pausedSurface : Color.clear)
                    .cornerRadius(Tokens.Radii.button)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 14)
        .frame(width: 210)
        .frame(maxHeight: .infinity, alignment: .topLeading)
        .background(Tokens.Colors.sidebar)
        .overlay(alignment: .trailing) {
            Rectangle().fill(Tokens.Colors.divider).frame(width: 1)
        }
    }

    @ViewBuilder
    private var detailContent: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let err = settings.validationError {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundColor(Tokens.Colors.stateBlocked)
                    Text(err)
                        .font(.system(size: Tokens.TypeScale.bodySmall, weight: .medium))
                        .foregroundColor(Tokens.Colors.dangerControlText)
                    Spacer()
                    Button("Dismiss") { settings.validationError = nil }
                        .buttonStyle(.plain)
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.dangerTextMuted)
                }
                .padding(10)
                .background(Tokens.Colors.dangerSurface)
                .cornerRadius(Tokens.Radii.strip)
                .overlay(
                    RoundedRectangle(cornerRadius: Tokens.Radii.strip)
                        .stroke(Tokens.Colors.danger.opacity(0.6), lineWidth: 1)
                )
            } else if let notice = settings.statusNotice {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle.fill")
                        .foregroundColor(Tokens.Colors.stateDone)
                    Text(notice)
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textSecondary)
                    Spacer()
                }
                .padding(10)
                .background(Tokens.Colors.chipDone)
                .cornerRadius(Tokens.Radii.strip)
            }

            switch settings.section {
            case .notifications:
                notificationsPage
            case .general:
                generalPage
            case .logbook:
                logbookPage
            case .statusLine:
                statusLinePage
            case .doctor:
                doctorPage
            }
        }
        .padding(.horizontal, 28)
        .padding(.vertical, 22)
    }

    // MARK: - Notifications (n1)

    private var notificationsPage: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Notifications")
                    .font(.system(size: Tokens.TypeScale.settingsTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Text("Watchkeeper tells you when a session has been waiting for you. Replying to the session cancels its pending pings.")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Tokens.Colors.textMuted)
            }

            sendToCard

            HStack(alignment: .top, spacing: 16) {
                whenCard.frame(maxWidth: .infinity, alignment: .topLeading)
                quietCard.frame(maxWidth: .infinity, alignment: .topLeading)
            }

            remindersCard

            HStack(alignment: .top, spacing: 16) {
                limitsCard.frame(maxWidth: .infinity, alignment: .topLeading)
                rulesCard.frame(maxWidth: .infinity, alignment: .topLeading)
            }

            previewCard
        }
    }

    private var sendToCard: some View {
        SettingsCard {
            Text("Send to")
                .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            HStack(spacing: 12) {
                iconBox(glyph: .display)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Mac notifications")
                        .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                        .foregroundColor(Tokens.Colors.text)
                    Text("Banners with Jump and Mute buttons")
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textDim)
                }
                Spacer()
                soundMenu
                SettingsButton("Send test", kind: .secondary, height: Tokens.Sizes.buttonHeightSm) {
                    Task { await settings.sendTest(channel: "desktop") }
                }
                WKPillToggle(isOn: settings.desktopEnabled, label: "Mac notifications") { next in
                    settings.desktopEnabled = next
                    Task { await settings.saveNotifyChannels(changed: "desktop") }
                }
            }
            fieldError("notify.desktop", "notify_sound", "test_desktop")

            Divider().overlay(Tokens.Colors.divider)

            HStack(spacing: 12) {
                iconBox("bubble.left")
                VStack(alignment: .leading, spacing: 1) {
                    Text("Slack")
                        .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                        .foregroundColor(Tokens.Colors.text)
                    slackStatusLine
                }
                Spacer()
                // "Change channel…" comes with Slack app mode (M8); until
                // then the link changes only through install.sh (rule 3).
                SettingsButton("Send test", kind: .secondary, height: Tokens.Sizes.buttonHeightSm) {
                    Task { await settings.sendTest(channel: "slack") }
                }
                WKPillToggle(isOn: settings.slackEnabled, label: "Slack") { next in
                    settings.slackEnabled = next
                    Task { await settings.saveNotifyChannels(changed: "slack") }
                }
            }
            fieldError("notify.slack", "test_slack")
        }
    }

    /// A refused value, in words, next to its control (settings.md §5).
    @ViewBuilder
    private func fieldError(_ keys: String...) -> some View {
        if let msg = keys.compactMap({ settings.fieldErrors[$0] }).first {
            HStack(alignment: .top, spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 11))
                    .foregroundColor(Tokens.Colors.stateBlocked)
                Text(msg)
                    .font(.system(size: Tokens.TypeScale.meta, weight: .medium))
                    .foregroundColor(Tokens.Colors.dangerControlText)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    @Environment(\.watchkeeperIsSnapshot) private var isSnapshot

    /// The sound pill's words, as n1 writes them.
    static func soundPill(_ sound: String) -> String {
        "Sound: \(sound) ▾"
    }

    @ViewBuilder
    private var soundMenu: some View {
        let label = Text(Self.soundPill(settings.notifySound))
            .font(.system(size: Tokens.TypeScale.bodySmall))
            .foregroundColor(Tokens.Colors.text)
            .padding(.horizontal, 10)
            .frame(height: Tokens.Sizes.buttonHeightSm)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.button)
                    .stroke(Tokens.Colors.border, lineWidth: 1)
            )

        if isSnapshot {
            label
        } else {
            Menu {
                ForEach(SettingsModel.soundOptions, id: \.self) { opt in
                    Button(opt) {
                        settings.notifySound = opt
                        Task { await settings.setSetting("notify_sound", opt) }
                    }
                }
            } label: {
                label
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
        }
    }

    @ViewBuilder
    private var slackStatusLine: some View {
        let slack = settings.signals.slack
        if slack.connected {
            HStack(spacing: 4) {
                Text("✓ connected")
                    .foregroundColor(Tokens.Colors.stateDone)
                if let ch = slack.channelName, !ch.isEmpty {
                    Text("· \(ch)")
                        .foregroundColor(Tokens.Colors.textDim)
                }
            }
            .font(.system(size: Tokens.TypeScale.meta))
        } else {
            Text("Not connected · run installer with --notifications")
                .font(.system(size: Tokens.TypeScale.meta))
                .foregroundColor(Tokens.Colors.textDim)
        }
    }

    private var whenCard: some View {
        SettingsCard {
            Text("Ping me when a session")
                .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            WKCheckRow("asks a question", checked: settings.onQuestion) { next in
                settings.onQuestion = next
                Task { await settings.saveTriggers() }
            }
            WKCheckRow("shows a permission prompt", checked: settings.onPermission) { next in
                settings.onPermission = next
                Task { await settings.saveTriggers() }
            }
            WKCheckRow("says it is blocked", checked: settings.onBlocked) { next in
                settings.onBlocked = next
                Task { await settings.saveTriggers() }
            }
            WKCheckRow("finishes", note: "(once, no reminders)", checked: settings.notifyDone) { next in
                settings.notifyDone = next
                Task { await settings.setSetting("notify_done", next ? "1" : "0") }
            }
            fieldError("notify_on", "notify_done")
        }
    }

    private var quietCard: some View {
        SettingsCard {
            HStack {
                Text("Quiet hours")
                    .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Spacer()
                WKPillToggle(isOn: settings.quietHoursEnabled, label: "Quiet hours") { next in
                    settings.quietHoursEnabled = next
                    Task { await settings.saveQuietHours() }
                }
            }

            HStack(spacing: 8) {
                Text("From")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Tokens.Colors.textMuted)
                hourStepper(hour: settings.quietFrom) { next in
                    settings.quietFrom = next
                    settings.quietHoursEnabled = true
                    Task { await settings.saveQuietHours() }
                }
                Text("to")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Tokens.Colors.textMuted)
                hourStepper(hour: settings.quietTo) { next in
                    settings.quietTo = next
                    settings.quietHoursEnabled = true
                    Task { await settings.saveQuietHours() }
                }
                Spacer()
            }

            HStack(spacing: 4) {
                ForEach(SettingsModel.weekdaysOrder, id: \.self) { day in
                    let isQuiet = settings.quietDays.contains(day)
                    Button {
                        Task { await settings.toggleQuietDay(day) }
                    } label: {
                        Text(SettingsModel.weekdayLabels[day] ?? day)
                            .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                            .foregroundColor(isQuiet ? Tokens.Colors.accent : Tokens.Colors.text)
                            .frame(width: 32, height: 26)
                            .background(isQuiet ? Tokens.Colors.pausedSurface : Tokens.Colors.control)
                            .cornerRadius(Tokens.Radii.strip)
                            .overlay(
                                RoundedRectangle(cornerRadius: Tokens.Radii.strip)
                                    .stroke(isQuiet ? Tokens.Colors.accent : Color.clear, lineWidth: 1)
                            )
                    }
                    .buttonStyle(.plain)
                }
            }

            Text("Weekends highlighted: quiet all day. Waiting sessions get one message when quiet hours end.")
                .font(.system(size: Tokens.TypeScale.meta))
                .foregroundColor(Tokens.Colors.textDim)
                .fixedSize(horizontal: false, vertical: true)
            fieldError("quiet_hours", "quiet_all_day")
        }
    }

    private func hourStepper(hour: Int, onChange: @escaping (Int) -> Void) -> some View {
        Button {
            onChange((hour + 1) % 24)
        } label: {
            Text(String(format: "%02d:00", hour))
                .font(.system(size: Tokens.TypeScale.body, design: .monospaced))
                .foregroundColor(Tokens.Colors.text)
                .padding(.horizontal, 12)
                .frame(height: Tokens.Sizes.buttonHeight)
                .background(Tokens.Colors.popover)
                .cornerRadius(Tokens.Radii.button)
                .overlay(
                    RoundedRectangle(cornerRadius: Tokens.Radii.button)
                        .stroke(Tokens.Colors.border, lineWidth: 1)
                )
        }
        .buttonStyle(.plain)
    }

    private var remindersCard: some View {
        let maxMinutes = max(120, settings.steps.map(\.minutes).max() ?? 120)
        return SettingsCard {
            HStack {
                Text("Reminders")
                    .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Spacer()
                Text("Times count from when the session started waiting")
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
            }

            GeometryReader { geo in
                let w = max(1, geo.size.width)
                let lastMin = settings.steps.map(\.minutes).max() ?? 0
                let fillWidth = w * CGFloat(min(lastMin, maxMinutes)) / CGFloat(maxMinutes)

                ZStack(alignment: .topLeading) {
                    RoundedRectangle(cornerRadius: 2)
                        .fill(Tokens.Colors.control)
                        .frame(height: 4)
                        .offset(y: 24)

                    RoundedRectangle(cornerRadius: 2)
                        .fill(Tokens.Colors.warningBorder)
                        .frame(width: max(0, fillWidth), height: 4)
                        .offset(y: 24)

                    ForEach(settings.steps) { step in
                        let frac = min(1.0, max(0.0, CGFloat(step.minutes) / CGFloat(maxMinutes)))
                        let x = w * frac
                        Text(Format.age(seconds: Int64(step.minutes * 60)))
                            .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                            .foregroundColor(Tokens.Colors.accent)
                            .position(x: min(max(16, x), w - 16), y: 8)
                        Circle()
                            .fill(Tokens.Colors.accent)
                            .frame(width: 14, height: 14)
                            .overlay(Circle().stroke(Tokens.Colors.surface, lineWidth: 2))
                            .position(x: min(max(8, x), w - 8), y: 26)
                    }

                    Text("0")
                        .font(.system(size: Tokens.TypeScale.sectionLabel))
                        .foregroundColor(Tokens.Colors.textDim)
                        .offset(x: 0, y: 32)
                    Text(Format.age(seconds: Int64(maxMinutes * 60)))
                        .font(.system(size: Tokens.TypeScale.sectionLabel))
                        .foregroundColor(Tokens.Colors.textDim)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .offset(y: 32)
                }
            }
            .frame(height: 46)

            HStack(alignment: .top, spacing: 10) {
                ForEach(Array(settings.steps.enumerated()), id: \.element.id) { idx, step in
                    stepCard(idx: idx, total: settings.steps.count, step: step)
                        .frame(maxWidth: .infinity)
                }

                Button {
                    Task { await settings.addReminderStep() }
                } label: {
                    Text("+ Add reminder")
                        .font(.system(size: Tokens.TypeScale.bodySmall, weight: .medium))
                        .foregroundColor(Tokens.Colors.textMuted)
                        .frame(width: 118)
                        .frame(minHeight: 92, maxHeight: .infinity)
                        .overlay(
                            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                                .strokeBorder(Tokens.Colors.barEmpty, style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                        )
                }
                .buttonStyle(.plain)
            }
            fieldError("notify_steps")
        }
    }

    private func stepCard(idx: Int, total: Int, step: ReminderStepDraft) -> some View {
        let title = idx == 0 ? "First ping" : (idx == total - 1 ? "Last reminder" : "Reminder")
        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title)
                    .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                    .foregroundColor(Tokens.Colors.textMuted)
                Spacer()
                if total > 1 {
                    Button {
                        Task { await settings.removeReminderStep(id: step.id) }
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                    .buttonStyle(.plain)
                }
            }

            HStack(spacing: 6) {
                miniStepButton("−") {
                    Task { await settings.setStepMinutes(id: step.id, to: step.minutes - 5) }
                }
                Text("\(step.minutes) min")
                    .font(.system(size: Tokens.TypeScale.body, weight: .semibold).monospacedDigit())
                    .foregroundColor(Tokens.Colors.text)
                    .frame(minWidth: 50)
                miniStepButton("+") {
                    Task { await settings.setStepMinutes(id: step.id, to: step.minutes + 5) }
                }
            }

            // No "Through Focus" chip: Time Sensitive banners need an
            // entitlement only a Developer ID build has (rule 3). A flag
            // already stored is shown as it is, not offered.
            HStack(spacing: 4) {
                stepChip("Mac", active: step.desktop) {
                    Task { await settings.toggleStepChannel(id: step.id, slack: false) }
                }
                stepChip("Slack", active: step.slack) {
                    Task { await settings.toggleStepChannel(id: step.id, slack: true) }
                }
            }
            if step.focus {
                Text(SettingsWords.focusStored)
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tokens.Colors.popover)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.divider, lineWidth: 1)
        )
    }

    private func miniStepButton(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)
                .frame(width: 24, height: 24)
                .background(Tokens.Colors.control)
                .cornerRadius(Tokens.Radii.strip)
        }
        .buttonStyle(.plain)
    }

    private func stepChip(_ title: String, active: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: Tokens.TypeScale.meta, weight: active ? .semibold : .regular))
                .foregroundColor(active ? Tokens.Colors.onAccent : Tokens.Colors.textMuted)
                .fixedSize(horizontal: true, vertical: false)
                .padding(.horizontal, 7)
                .frame(height: 22)
                .background(active ? Tokens.Colors.accent : Color.clear)
                .cornerRadius(Tokens.Radii.strip)
                .overlay(
                    RoundedRectangle(cornerRadius: Tokens.Radii.strip)
                        .stroke(active ? Color.clear : Tokens.Colors.border, lineWidth: 1)
                )
        }
        .buttonStyle(.plain)
    }

    private var limitsCard: some View {
        SettingsCard {
            Text("Limits and detail")
                .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            HStack(spacing: 8) {
                Text("At most per day")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Tokens.Colors.text)
                Spacer()
                miniStepButton("−") {
                    Task { await settings.stepDailyMax(by: -1) }
                }
                Text("\(settings.dailyMax)")
                    .font(.system(size: Tokens.TypeScale.body, weight: .semibold).monospacedDigit())
                    .foregroundColor(Tokens.Colors.text)
                    .frame(minWidth: 28)
                miniStepButton("+") {
                    Task { await settings.stepDailyMax(by: 1) }
                }
                Text("\(settings.signals.sentToday) sent today")
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("What a message shows")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Tokens.Colors.text)

                HStack(spacing: 3) {
                    detailSegment("Mission and next step", value: "mission")
                    detailSegment("Folder only", value: "minimal")
                }
                .padding(3)
                .background(Tokens.Colors.popover)
                .cornerRadius(Tokens.Radii.row)

                Text("Never your prompts, the transcript or your code.")
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
            }
            fieldError("notify_daily_max", "notify_detail")
        }
    }

    private func detailSegment(_ title: String, value: String) -> some View {
        let active = settings.detailMode == value
        return Button {
            settings.detailMode = value
            Task { await settings.setSetting("notify_detail", value) }
        } label: {
            Text(title)
                .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                .foregroundColor(active ? Tokens.Colors.text : Tokens.Colors.textMuted)
                .frame(maxWidth: .infinity)
                .frame(height: Tokens.Sizes.buttonHeightSm)
                .background(active ? Tokens.Colors.control : Color.clear)
                .cornerRadius(Tokens.Radii.button)
        }
        .buttonStyle(.plain)
    }

    private var rulesCard: some View {
        SettingsCard {
            Text("Rules for some folders")
                .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            ForEach(Array(settings.rules.enumerated()), id: \.offset) { idx, rule in
                HStack(spacing: 10) {
                    Text(rule.folder)
                        .font(.system(size: Tokens.TypeScale.bodySmall, design: .monospaced))
                        .foregroundColor(Tokens.Colors.text)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(Tokens.Colors.pausedSurface)
                        .cornerRadius(Tokens.Radii.menuHighlight)
                    Text(settings.describe(rule))
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textSecondary)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 4)
                    Button("Edit") {
                        editingRuleIndex = idx
                        ruleFolder = rule.folder
                        ruleWhen = rule.when
                        ruleDesktop = rule.channels?.contains("desktop") ?? false
                        ruleSlack = rule.channels?.contains("slack") ?? false
                        addingRule = true
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.text)
                    .padding(.horizontal, 8)
                    .frame(height: Tokens.Sizes.buttonHeightXs)
                    .background(Tokens.Colors.control)
                    .cornerRadius(Tokens.Radii.strip)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(Tokens.Colors.popover)
                .cornerRadius(Tokens.Radii.pill)
            }

            if addingRule {
                ruleEditorForm
            } else {
                Button {
                    editingRuleIndex = nil
                    ruleFolder = ""
                    ruleWhen = "now"
                    ruleDesktop = false
                    ruleSlack = false
                    addingRule = true
                } label: {
                    Text("+ Add a folder rule")
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textMuted)
                        .padding(.horizontal, 10)
                        .frame(height: Tokens.Sizes.buttonHeightSmall)
                        .overlay(
                            RoundedRectangle(cornerRadius: Tokens.Radii.button)
                                .strokeBorder(Tokens.Colors.barEmpty, style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                        )
                }
                .buttonStyle(.plain)
            }
            fieldError("rules")
        }
    }

    private var ruleEditorForm: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                TextField("folder or pattern", text: $ruleFolder)
                    .textFieldStyle(.plain)
                    .font(.system(size: Tokens.TypeScale.bodySmall, design: .monospaced))
                    .padding(.horizontal, 8)
                    .frame(height: 26)
                    .background(Tokens.Colors.input)
                    .cornerRadius(Tokens.Radii.strip)
                stepChip("now", active: ruleWhen == "now") { ruleWhen = "now" }
                stepChip("never", active: ruleWhen == "never") { ruleWhen = "never" }
            }
            if ruleWhen == "now" {
                HStack(spacing: 6) {
                    stepChip("Mac", active: ruleDesktop) { ruleDesktop.toggle() }
                    stepChip("Slack", active: ruleSlack) { ruleSlack.toggle() }
                    if !ruleDesktop && !ruleSlack {
                        Text("Uses the Send to channels")
                            .font(.system(size: Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                }
            }
            HStack(spacing: 8) {
                SettingsButton("Save rule", kind: .accent, height: Tokens.Sizes.buttonHeightXs) {
                    let cleanFolder = ruleFolder.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !cleanFolder.isEmpty else { return }
                    var chs: [String] = []
                    if ruleWhen == "now" {
                        if ruleDesktop { chs.append("desktop") }
                        if ruleSlack { chs.append("slack") }
                    }
                    // No channel picked: the rule keeps none of its own (uses `notify`).
                    let newRule = FolderRule(folder: cleanFolder, when: ruleWhen, channels: chs.isEmpty ? nil : chs)
                    var next = settings.rules
                    if let idx = editingRuleIndex, idx < next.count {
                        next[idx] = newRule
                    } else {
                        next.append(newRule)
                    }
                    addingRule = false
                    Task { await settings.saveRules(next) }
                }
                if let idx = editingRuleIndex, idx < settings.rules.count {
                    SettingsButton("Delete", kind: .danger, height: Tokens.Sizes.buttonHeightXs) {
                        var next = settings.rules
                        next.remove(at: idx)
                        addingRule = false
                        Task { await settings.saveRules(next) }
                    }
                }
                SettingsButton("Cancel", kind: .ghost, height: Tokens.Sizes.buttonHeightXs) {
                    addingRule = false
                }
            }
        }
        .padding(10)
        .background(Tokens.Colors.popover)
        .cornerRadius(Tokens.Radii.pill)
    }

    private var previewCard: some View {
        let preview = settings.previewBanner
        let slack = settings.slackPreview
        return SettingsCard {
            Text("Preview")
                .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            HStack(alignment: .top, spacing: 16) {
                HStack(alignment: .top, spacing: 10) {
                    RoundedRectangle(cornerRadius: Tokens.Notification.appIconRadius)
                        .fill(Tokens.Notification.appIconBackground)
                        .frame(width: 34, height: 34)
                        .overlay(AnchorIcon(size: 19, color: Tokens.Colors.accent))

                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text("Watchkeeper")
                                .font(.system(size: 11.5, weight: .semibold))
                            Spacer()
                            Text("now")
                                .font(.system(size: 11.5))
                        }
                        .foregroundColor(Tokens.Notification.bannerLightMeta)

                        Text(preview.title)
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundColor(Tokens.Notification.bannerLightTitle)
                        if let sub = preview.subtitle {
                            Text(sub)
                                .font(.system(size: Tokens.TypeScale.body))
                                .foregroundColor(Tokens.Notification.bannerLightTitle)
                        }
                        Text(preview.body)
                            .font(.system(size: Tokens.TypeScale.body))
                            .foregroundColor(Tokens.Notification.bannerLightBody)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Tokens.Notification.bannerLightBackground)
                .cornerRadius(Tokens.Radii.large)

                HStack(alignment: .top, spacing: 10) {
                    RoundedRectangle(cornerRadius: Tokens.Notification.appIconRadius)
                        .fill(Tokens.Notification.appIconBackground)
                        .frame(width: 34, height: 34)
                        .overlay(AnchorIcon(size: 19, color: Tokens.Colors.accent))

                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text("Watchkeeper")
                                .font(.system(size: 12.5, weight: .bold))
                                .foregroundColor(Tokens.Notification.bannerLightTitle)
                            Text("APP")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundColor(Tokens.Notification.bannerLightBody)
                                .padding(.horizontal, 4)
                                .background(Tokens.Notification.bannerLightButton)
                                .cornerRadius(3)
                            Text(slack.time)
                                .font(.system(size: 12))
                                .foregroundColor(Tokens.Notification.bannerLightMeta)
                        }
                        (Text("\(slack.emoji) ") + Text(slack.folder).bold() + Text(slack.tail))
                            .font(.system(size: 13.5))
                            .foregroundColor(Tokens.Notification.bannerLightTitle)
                            .fixedSize(horizontal: false, vertical: true)
                        if let next = slack.next {
                            Text(next)
                                .font(.system(size: 13.5))
                                .foregroundColor(Tokens.Notification.bannerLightTitle)
                        }
                    }
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.white)
                .cornerRadius(Tokens.Radii.card)
            }
        }
    }

    // MARK: - Other Sections

    private var generalPage: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("General")
                .font(.system(size: Tokens.TypeScale.settingsTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            SettingsCard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Mark session stale after")
                            .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                            .foregroundColor(Tokens.Colors.text)
                        Text("Shows an amber wait duration in the menu bar and status line")
                            .font(.system(size: Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                    Spacer()
                    miniStepButton("−") {
                        settings.staleMinutes = max(1, settings.staleMinutes - 5)
                        Task { await settings.setSetting("stale_minutes", "\(settings.staleMinutes)") }
                    }
                    Text("\(settings.staleMinutes) min")
                        .font(.system(size: Tokens.TypeScale.body, weight: .semibold).monospacedDigit())
                        .foregroundColor(Tokens.Colors.text)
                        .frame(minWidth: 54)
                    miniStepButton("+") {
                        settings.staleMinutes = min(240, settings.staleMinutes + 5)
                        Task { await settings.setSetting("stale_minutes", "\(settings.staleMinutes)") }
                    }
                }
                fieldError("stale_minutes")
            }

            SettingsCard {
                Text("Storage")
                    .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                ForEach(settings.dataStats.folders) { folder in
                    HStack {
                        Text(folder.name)
                            .font(.system(size: Tokens.TypeScale.bodySmall, design: .monospaced))
                            .foregroundColor(Tokens.Colors.textSecondary)
                        Spacer()
                        Text("\(folder.files) files · \(folder.bytes) B")
                            .font(.system(size: Tokens.TypeScale.meta).monospacedDigit())
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                }
            }
        }
    }

    private var logbookPage: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Logbook")
                .font(.system(size: Tokens.TypeScale.settingsTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            SettingsCard {
                HStack {
                    Text("Archive idle sessions after")
                        .foregroundColor(Tokens.Colors.text)
                    Spacer()
                    miniStepButton("−") {
                        settings.logbookAfter = max(5, settings.logbookAfter - 15)
                        Task { await settings.setSetting("logbook_after", "\(settings.logbookAfter)") }
                    }
                    Text("\(settings.logbookAfter) min")
                        .foregroundColor(Tokens.Colors.text)
                        .frame(minWidth: 56)
                    miniStepButton("+") {
                        settings.logbookAfter = min(480, settings.logbookAfter + 15)
                        Task { await settings.setSetting("logbook_after", "\(settings.logbookAfter)") }
                    }
                }
                Divider().overlay(Tokens.Colors.divider)
                HStack {
                    Text("Keep logbook for")
                        .foregroundColor(Tokens.Colors.text)
                    Spacer()
                    miniStepButton("−") {
                        settings.logbookDays = max(1, settings.logbookDays - 5)
                        Task { await settings.setSetting("logbook_days", "\(settings.logbookDays)") }
                    }
                    Text("\(settings.logbookDays) days")
                        .foregroundColor(Tokens.Colors.text)
                        .frame(minWidth: 64)
                    miniStepButton("+") {
                        settings.logbookDays = min(365, settings.logbookDays + 5)
                        Task { await settings.setSetting("logbook_days", "\(settings.logbookDays)") }
                    }
                }
                Divider().overlay(Tokens.Colors.divider)
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Summaries")
                            .foregroundColor(Tokens.Colors.text)
                        Text("AI mode uses Haiku at session end")
                            .font(.system(size: Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                    Spacer()
                    stepChip("basic", active: settings.logbookSummary == "basic") {
                        settings.logbookSummary = "basic"
                        Task { await settings.setSetting("logbook_summary", "basic") }
                    }
                    stepChip("ai", active: settings.logbookSummary == "ai") {
                        settings.logbookSummary = "ai"
                        Task { await settings.setSetting("logbook_summary", "ai") }
                    }
                }
                fieldError("logbook_after", "logbook_days", "logbook_summary")
            }
        }
    }

    private var statusLinePage: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Status line")
                .font(.system(size: Tokens.TypeScale.settingsTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            SettingsCard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Remind Claude if it forgets the footer")
                            .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                            .foregroundColor(Tokens.Colors.text)
                        Text("Sets enforce_footer=1 (asks once on Stop when missing)")
                            .font(.system(size: Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                    Spacer()
                    WKPillToggle(isOn: settings.enforceFooter, label: "Enforce status line") { next in
                        settings.enforceFooter = next
                        Task { await settings.setSetting("enforce_footer", next ? "1" : "0") }
                    }
                }
                fieldError("enforce_footer")
            }
        }
    }

    private var doctorPage: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("Doctor")
                    .font(.system(size: Tokens.TypeScale.settingsTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Spacer()
                SettingsButton("Run checks", systemImage: "arrow.clockwise", kind: .secondary) {
                    Task { await settings.runDoctor() }
                }
            }

            SettingsCard {
                if settings.doctorChecks.isEmpty {
                    Text("Click Run checks to inspect hooks, agent, Watchkeeper.app, notifications, and Slack.")
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textMuted)
                } else {
                    ForEach(settings.doctorChecks) { chk in
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: chk.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .foregroundColor(chk.ok ? Tokens.Colors.stateDone : (chk.level == "error" ? Tokens.Colors.stateBlocked : Tokens.Colors.accent))
                            VStack(alignment: .leading, spacing: 2) {
                                Text(chk.title)
                                    .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                                    .foregroundColor(Tokens.Colors.text)
                                Text(chk.detail)
                                    .font(.system(size: Tokens.TypeScale.meta))
                                    .foregroundColor(Tokens.Colors.textMuted)
                            }
                            Spacer()
                            if let fix = chk.fixCommand, !fix.isEmpty {
                                SettingsButton("Copy fix", kind: .secondary, height: Tokens.Sizes.buttonHeightXs) {
                                    appModel.copyCommand(fix)
                                }
                            }
                        }
                        if chk.id != settings.doctorChecks.last?.id {
                            Divider().overlay(Tokens.Colors.divider)
                        }
                    }
                }
            }
        }
    }

    private func iconBox(_ systemImage: String) -> some View {
        RoundedRectangle(cornerRadius: Tokens.Radii.pill)
            .fill(Tokens.Colors.pausedSurface)
            .frame(width: 32, height: 32)
            .overlay(
                Image(systemName: systemImage)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundColor(Tokens.Colors.text)
            )
    }

    private func iconBox(glyph: SettingsGlyph) -> some View {
        RoundedRectangle(cornerRadius: Tokens.Radii.pill)
            .fill(Tokens.Colors.pausedSurface)
            .frame(width: 32, height: 32)
            .overlay(SettingsGlyphView(glyph: glyph, size: 16, color: Tokens.Colors.text))
    }
}

/// A settings line icon: the design's path, stroke 2 of 24, round ends.
struct SettingsGlyphView: View {
    let glyph: SettingsGlyph
    let size: CGFloat
    let color: Color

    var body: some View {
        SettingsGlyphShape(glyph: glyph)
            .stroke(color, style: StrokeStyle(lineWidth: 2 * size / 24, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
    }
}

/// The n1 design's SVG paths (24-unit view box) for the settings icons.
struct SettingsGlyphShape: Shape {
    let glyph: SettingsGlyph

    func path(in rect: CGRect) -> Path {
        let u = min(rect.width, rect.height) / 24
        let x0 = rect.midX - 12 * u
        let y0 = rect.midY - 12 * u
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x0 + x * u, y: y0 + y * u) }
        var path = Path()
        func line(_ a: CGPoint, _ b: CGPoint) {
            path.move(to: a)
            path.addLine(to: b)
        }
        switch glyph {
        case .general:
            // M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6
            line(p(4, 21), p(4, 14)); line(p(4, 10), p(4, 3))
            line(p(12, 21), p(12, 12)); line(p(12, 8), p(12, 3))
            line(p(20, 21), p(20, 16)); line(p(20, 12), p(20, 3))
            line(p(1, 14), p(7, 14)); line(p(9, 8), p(15, 8)); line(p(17, 16), p(23, 16))
        case .logbook:
            // M5 4h11a3 3 0 0 1 3 3v13H8a3 3 0 0 1-3-3z M9 9h6M9 13h6
            path.move(to: p(5, 4))
            path.addLine(to: p(16, 4))
            path.addArc(tangent1End: p(19, 4), tangent2End: p(19, 7), radius: 3 * u)
            path.addLine(to: p(19, 20))
            path.addLine(to: p(8, 20))
            path.addArc(tangent1End: p(5, 20), tangent2End: p(5, 17), radius: 3 * u)
            path.closeSubpath()
            line(p(9, 9), p(15, 9)); line(p(9, 13), p(15, 13))
        case .statusLine:
            // m5 8 4 4-4 4M12 16h7
            path.move(to: p(5, 8))
            path.addLine(to: p(9, 12))
            path.addLine(to: p(5, 16))
            line(p(12, 16), p(19, 16))
        case .display:
            // rect x=2 y=4 w=20 h=13 rx=2; M8 21h8M12 17v4
            path.addRoundedRect(
                in: CGRect(origin: p(2, 4), size: CGSize(width: 20 * u, height: 13 * u)),
                cornerSize: CGSize(width: 2 * u, height: 2 * u)
            )
            line(p(8, 21), p(16, 21)); line(p(12, 17), p(12, 21))
        }
        return path
    }
}

private struct SettingsCard<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            content()
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.windowCard)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.windowCard)
                .stroke(Tokens.Colors.divider, lineWidth: 1)
        )
    }
}

private struct WKPillToggle: View {
    let isOn: Bool
    let label: String
    let onToggle: (Bool) -> Void

    var body: some View {
        Button {
            onToggle(!isOn)
        } label: {
            HStack {
                if isOn { Spacer(minLength: 0) }
                Circle()
                    .fill(Color.white)
                    .frame(width: 16, height: 16)
                if !isOn { Spacer(minLength: 0) }
            }
            .padding(2)
            .frame(width: 36, height: 20)
            .background(isOn ? Tokens.Colors.accent : Tokens.Colors.control)
            .cornerRadius(10)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityValue(isOn ? "on" : "off")
    }
}

private struct WKCheckRow: View {
    let title: String
    var note: String? = nil
    let checked: Bool
    let onChange: (Bool) -> Void

    init(_ title: String, note: String? = nil, checked: Bool, onChange: @escaping (Bool) -> Void) {
        self.title = title
        self.note = note
        self.checked = checked
        self.onChange = onChange
    }

    var body: some View {
        Button {
            onChange(!checked)
        } label: {
            HStack(spacing: 10) {
                RoundedRectangle(cornerRadius: Tokens.Radii.bar)
                    .fill(checked ? Tokens.Colors.accent : Color.clear)
                    .frame(width: 16, height: 16)
                    .overlay(
                        RoundedRectangle(cornerRadius: Tokens.Radii.bar)
                            .stroke(checked ? Color.clear : Tokens.Colors.chartBar, lineWidth: 1)
                    )
                    .overlay {
                        if checked {
                            Text("✓")
                                .font(.system(size: 11, weight: .bold))
                                .foregroundColor(Tokens.Colors.onAccent)
                        }
                    }
                Text(title)
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Tokens.Colors.text)
                if let note {
                    Text(note)
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textDim)
                }
                Spacer()
            }
            .padding(.vertical, 3)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// A button of the settings window (`n1`): amber, outlined, danger or ghost, with a 2 pt
/// accent focus ring. The panel's buttons use `WKButtonStyle`.
struct SettingsButton: View {
    enum Kind {
        case accent
        case secondary
        case danger
        case ghost
    }

    let title: String
    let systemImage: String?
    let kind: Kind
    let height: CGFloat
    let action: () -> Void

    @State private var isHovered = false
    @FocusState private var isFocused: Bool

    init(
        _ title: String,
        systemImage: String? = nil,
        kind: Kind = .secondary,
        height: CGFloat = Tokens.Sizes.buttonHeightSm,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.systemImage = systemImage
        self.kind = kind
        self.height = height
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                if let systemImage {
                    Image(systemName: systemImage)
                        .font(.system(size: Tokens.TypeScale.meta, weight: .medium))
                }
                Text(title)
                    .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                    .lineLimit(1)
            }
            .foregroundColor(foregroundColor)
            .padding(.horizontal, 10)
            .frame(height: height)
            .background(backgroundColor)
            .cornerRadius(Tokens.Radii.button)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.button)
                    .stroke(borderColor, lineWidth: 1)
            )
        }
        .buttonStyle(PressedStyle())
        .focusable()
        .focused($isFocused)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.button)
                .stroke(Tokens.Colors.accent, lineWidth: isFocused ? 2 : 0)
        )
        .onHover { isHovered = $0 }
    }

    private var foregroundColor: Color {
        switch kind {
        case .accent: Tokens.Colors.onAccent
        case .secondary, .ghost: Tokens.Colors.text
        case .danger: Tokens.Colors.dangerControlText
        }
    }

    private var backgroundColor: Color {
        switch kind {
        case .accent:
            isHovered ? Tokens.Colors.accent.opacity(0.9) : Tokens.Colors.accent
        case .secondary:
            isHovered ? Tokens.Colors.control : Tokens.Colors.rowSelected
        case .danger:
            isHovered ? Tokens.Colors.dangerControl.opacity(0.9) : Tokens.Colors.dangerControl
        case .ghost:
            isHovered ? Tokens.Colors.rowSelected : .clear
        }
    }

    private var borderColor: Color {
        switch kind {
        case .accent, .ghost: .clear
        case .secondary: Tokens.Colors.border
        case .danger: Tokens.Colors.danger.opacity(0.5)
        }
    }

    private struct PressedStyle: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .background(configuration.isPressed ? Tokens.Colors.control.opacity(0.35) : Color.clear)
                .cornerRadius(Tokens.Radii.button)
        }
    }
}
