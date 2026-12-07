import SwiftUI

/// The menu bar panel (`docs/design/menubar/m2`–`m5`): 400 pt wide, a fixed header and footer,
/// and a list that scrolls once the panel reaches 80 % of the screen.
public struct PanelView: View {
    @ObservedObject var model: AppModel
    let maxListHeight: CGFloat
    let animatePulse: Bool
    let scrollable: Bool

    public init(model: AppModel, maxListHeight: CGFloat, animatePulse: Bool = true, scrollable: Bool = true) {
        self.model = model
        self.maxListHeight = maxListHeight
        self.animatePulse = animatePulse
        self.scrollable = scrollable
    }

    public var body: some View {
        content
            .frame(width: Tokens.Sizes.popoverWidth)
            .background(Tokens.Colors.popover)
            .clipShape(RoundedRectangle(cornerRadius: Tokens.Radii.popover))
            .overlay(RoundedRectangle(cornerRadius: Tokens.Radii.popover).strokeBorder(Tokens.Colors.border, lineWidth: 1))
            .overlay(alignment: .bottom) { toast }
            .environment(\.colorScheme, .dark)
    }

    @ViewBuilder
    private var content: some View {
        switch model.screen {
        case .agentDown:
            // Rule 3: no stale rows, tabs or agent controls; the card says how to get it back.
            VStack(spacing: 0) {
                PanelHeader(model: model, compact: false)
                CardsView(model: model, cards: model.cards)
                    .padding(.horizontal, 10)
                    .padding(.top, 4)
                    .padding(.bottom, 4)
                SessionsFooter(model: model)
            }
        case .nothingRunning:
            NothingRunningView(model: model)
        case .detail(let sid):
            if let s = model.session(sid) {
                SessionDetailView(model: model, session: s)
            }
        case .logbook:
            LogbookView(model: model, maxListHeight: maxListHeight, scrollable: scrollable)
        case .sessions:
            VStack(spacing: 0) {
                PanelHeader(model: model, compact: false)
                ScrollList(maxHeight: maxListHeight, scrollable: scrollable, scrollTo: model.selectedSessionID) {
                    SessionsList(model: model, animatePulse: animatePulse)
                }
                SessionsFooter(model: model)
            }
        }
    }

    @ViewBuilder
    private var toast: some View {
        if let message = model.toast {
            Text(message)
                .font(WKFont.ui(Tokens.TypeScale.meta, .medium))
                .foregroundColor(Tokens.Colors.text)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .background(RoundedRectangle(cornerRadius: Tokens.Radii.button).fill(Tokens.Colors.control))
                .padding(.horizontal, 16)
                .padding(.bottom, 12)
                .accessibilityAddTraits(.updatesFrequently)
        }
    }
}

// MARK: Header and tabs (m2, m4)

struct PanelHeader: View {
    @ObservedObject var model: AppModel
    /// The logbook header has no channels chip and no subtitle.
    let compact: Bool

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                HStack(spacing: 8) {
                    AnchorIcon(size: 18)
                    Text(Copy.appName)
                        .font(WKFont.ui(Tokens.TypeScale.popoverTitle, .semibold))
                        .foregroundColor(Tokens.Colors.text)
                        .accessibilityAddTraits(.isHeader)
                }
                Spacer(minLength: 0)
                HStack(spacing: 6) {
                    // The channels come from the agent: no chip without them.
                    if !compact && model.agentReachable {
                        Button {
                            model.openSettings()
                        } label: {
                            HStack(spacing: 6) {
                                StrokeIcon(IconPaths.bell, box: 16, size: 13, lineWidth: 1.5, color: Tokens.Colors.textSecondary)
                                Text(model.snapshot.signals.channelSummary)
                            }
                        }
                        .buttonStyle(ChipButtonStyle())
                    }
                    // The settings window needs the agent (rule 3).
                    if model.canOpenSettings {
                        Button {
                            model.openSettings()
                        } label: {
                            StrokeIcon(IconPaths.sliders, box: 24, size: 15, lineWidth: 2, color: Tokens.Colors.textMuted)
                                .frame(width: Tokens.Sizes.buttonHeightSm, height: Tokens.Sizes.buttonHeightSmall)
                                .reportsFocus()
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Copy.settingsLabel)
                    }
                }
            }
            // As tall as the sliders button, so the header doesn't shrink when it is hidden.
            .frame(minHeight: Tokens.Sizes.buttonHeightSmall)
            .padding(.horizontal, Tokens.Sizes.popoverPadding)
            .padding(.top, 14)
            .padding(.bottom, compact ? 10 : 4)

            if !compact && model.agentReachable {
                Text(Presentation.subtitle(model.snapshot.sessions, now: model.now))
                    .font(WKFont.ui(Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, 42)
                    .padding(.trailing, Tokens.Sizes.popoverPadding)
                    .padding(.bottom, 10)
            }

            if model.agentReachable {
                TabsView(model: model)
                    .padding(.horizontal, Tokens.Sizes.popoverPadding)
                    .padding(.bottom, compact ? 10 : 6)
            }
        }
    }
}

/// The channels chip in the `m2` header ("Mac + Slack").
struct ChipButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(WKFont.ui(Tokens.TypeScale.meta))
            .foregroundColor(Tokens.Colors.textSecondary)
            .padding(.horizontal, 9)
            .frame(height: Tokens.Sizes.buttonHeightSmall)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.button).fill(
                configuration.isPressed ? Tokens.Colors.control : Tokens.Colors.rowSelected
            ))
            .reportsFocus()
    }
}

struct TabsView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        HStack(spacing: 0) {
            tab(.sessions) {
                HStack(spacing: 6) {
                    Text(Copy.tabSessions)
                    if model.waitingCount > 0 {
                        Text("\(model.waitingCount)").foregroundColor(Tokens.Colors.accent)
                    }
                }
            }
            tab(.logbook) { Text(Copy.tabLogbook) }
        }
        .padding(3)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.surface))
    }

    private func tab<L: View>(_ t: PanelTab, @ViewBuilder label: () -> L) -> some View {
        let active = model.activeTab == t
        return Button {
            model.switchTab(t)
        } label: {
            label()
                .font(WKFont.ui(Tokens.TypeScale.bodySmall, active ? .semibold : .medium))
                .foregroundColor(active ? Tokens.Colors.text : Tokens.Colors.textMuted)
                .frame(maxWidth: .infinity)
                .frame(height: Tokens.Sizes.buttonHeightSmall)
                .background(RoundedRectangle(cornerRadius: Tokens.Radii.button).fill(active ? Tokens.Colors.control : .clear))
                .contentShape(Rectangle())
                .reportsFocus()
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

// MARK: List

/// A list that grows with its content up to `maxHeight`, then scrolls.
struct ScrollList<Content: View>: View {
    let maxHeight: CGFloat
    let scrollable: Bool
    let scrollTo: String?
    @ViewBuilder let content: () -> Content
    @State private var height: CGFloat = 0

    var body: some View {
        if scrollable {
            ScrollViewReader { proxy in
                ScrollView(.vertical, showsIndicators: height > maxHeight) {
                    content()
                        .background(GeometryReader { g in
                            Color.clear.preference(key: ContentHeightKey.self, value: g.size.height)
                        })
                }
                .frame(height: min(height, maxHeight))
                .onPreferenceChange(ContentHeightKey.self) { height = $0 }
                .onChange(of: scrollTo) { id in
                    guard let id else { return }
                    withAnimation(.easeOut(duration: 0.12)) { proxy.scrollTo(id) }
                }
            }
        } else {
            content()
        }
    }
}

struct ContentHeightKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

struct SessionsList: View {
    @ObservedObject var model: AppModel
    let animatePulse: Bool

    var body: some View {
        let groups = model.groups
        VStack(alignment: .leading, spacing: 0) {
            let cards = model.cards
            if !cards.isEmpty {
                CardsView(model: model, cards: cards)
                    .padding(.horizontal, 10)
                    .padding(.top, 4)
                    .padding(.bottom, 4)
            }
            ForEach(Array(groups.enumerated()), id: \.element.id) { i, g in
                CapsLabel.section("\(g.title) · \(g.rows.count)", color: groupColor(g.group))
                    .padding(.horizontal, Tokens.Sizes.popoverPadding)
                    .padding(.top, i > 0 && groups[i - 1].group == 1 ? 12 : 10)
                    .padding(.bottom, g.group == 1 ? 6 : 4)
                    .accessibilityAddTraits(.isHeader)
                ForEach(Array(g.rows.enumerated()), id: \.element.id) { j, row in
                    Group {
                        if row.expanded {
                            WaitingRowView(model: model, row: row, animatePulse: animatePulse)
                                .padding(.top, j > 0 ? 2 : 0)
                        } else {
                            CompactRowView(model: model, row: row, animatePulse: animatePulse)
                        }
                    }
                    .padding(.horizontal, 8)
                    .id(row.id)
                }
            }
            if model.truncated {
                Text(Copy.showingMostUrgent)
                    .font(WKFont.ui(Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
                    .padding(.horizontal, Tokens.Sizes.popoverPadding)
                    .padding(.top, 8)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func groupColor(_ g: Int) -> Color {
        switch g {
        case 1: Tokens.Colors.stateNeedsYou
        case 2: Tokens.Colors.stateDone
        case 3: Tokens.Colors.stateIdle
        default: Tokens.Colors.stateWorking
        }
    }
}

func ageColor(_ tone: AgeTone) -> Color {
    switch tone {
    case .accent: Tokens.Colors.accent
    case .stale: Tokens.Colors.stateStale
    case .dim: Tokens.Colors.textDim
    }
}

/// A row in the needs-you group (`m2`): glyph, "folder · mission", the reason line, "Next:",
/// the age and pings on the right, and the buttons that work for it now.
struct WaitingRowView: View {
    @ObservedObject var model: AppModel
    let row: SessionRow
    let animatePulse: Bool
    @Environment(\.watchkeeperIsSnapshot) private var isSnapshot

    var body: some View {
        let s = row.session
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 8) {
                StateGlyphView(state: s.state, animate: animatePulse)
                    .padding(.top, 4)
                    .frame(width: 14)
                VStack(alignment: .leading, spacing: 2) {
                    FolderMissionText(folder: row.folder, mission: row.mission, size: Tokens.TypeScale.rowTitle)
                    detailLine
                    if let next = row.next {
                        Text(Copy.next(next))
                            .font(WKFont.ui(Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                            .lineLimit(2)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.openDetail(sid: s.sid) }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(row.voiceOver)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { model.openDetail(sid: s.sid) }
                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 4) {
                        if let age = row.age {
                            Text(age)
                                .font(WKFont.ui(Tokens.TypeScale.bodySmall, .semibold))
                                .foregroundColor(ageColor(row.ageTone))
                        }
                        if s.muted {
                            StrokeIcon(IconPaths.bellSlash, box: 16, size: 11, lineWidth: 1.5, color: Tokens.Colors.textDim)
                                .accessibilityLabel(Copy.mutedLabel)
                        }
                    }
                    if let pings = row.pings {
                        Text(pings)
                            .font(WKFont.ui(Tokens.TypeScale.sectionLabel))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                }
                .accessibilityHidden(true)
            }
            if !row.actions.isEmpty {
                HStack(spacing: 6) {
                    ForEach(row.actions, id: \.self) { a in
                        actionButton(a, s)
                    }
                }
                .padding(.leading, 22)
            }
        }
        .padding(.horizontal, 8)
        .padding(.top, 9)
        .padding(.bottom, 10)
        .background(RowBackground(selected: model.selectedSessionID == s.sid))
    }

    @ViewBuilder
    private var detailLine: some View {
        switch row.detail {
        case .asks(let q):
            secondary(Copy.asks(q)).lineLimit(2)
        case .wantsToRun(let cmd):
            (Text(Copy.wantsToRun + " ") + Text(cmd).font(WKFont.mono(Tokens.TypeScale.meta)).foregroundColor(Tokens.Colors.text))
                .font(WKFont.ui(Tokens.TypeScale.bodySmall))
                .foregroundColor(Tokens.Colors.textSecondary)
                .lineLimit(1)
                .truncationMode(.tail)
        case .permissionUnknown:
            secondary(Copy.wantsToRun + " " + Copy.permissionUnknown).lineLimit(1)
        case .blocked(let what):
            secondary(Copy.blocked(what)).lineLimit(2)
        case nil:
            EmptyView()
        }
    }

    private func secondary(_ text: String) -> Text {
        Text(text)
            .font(WKFont.ui(Tokens.TypeScale.bodySmall))
            .foregroundColor(Tokens.Colors.textSecondary)
    }

    @ViewBuilder
    private func actionButton(_ a: RowAction, _ s: Session) -> some View {
        switch a {
        case .jump:
            Button(Copy.jumpToTerminal) { model.perform(a, on: s) }
                .buttonStyle(WKButtonStyle(primaryKind(a, s)))
        case .copyAttach:
            Button(Copy.copyAttachCommand) { model.perform(a, on: s) }
                .buttonStyle(WKButtonStyle(primaryKind(a, s)))
        case .details:
            Button(Copy.details) { model.perform(a, on: s) }
                .buttonStyle(WKButtonStyle(.secondary))
        case .mute(let muted):
            Button(muted ? Copy.unmutePings : Copy.mutePings) { model.perform(a, on: s) }
                .buttonStyle(WKButtonStyle(.secondary))
        case .more:
            if isSnapshot {
                // ImageRenderer can't draw an AppKit menu button; draw its face.
                moreFace
            } else {
                Menu {
                    ForEach(row.more, id: \.self) { m in
                        Button(moreTitle(m)) { model.perform(m, on: s) }
                    }
                } label: {
                    moreFace.reportsFocus()
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .accessibilityLabel(Copy.moreActions(row.folder))
            }
        }
    }

    private var moreFace: some View {
        Text("⋯")
            .font(WKFont.ui(14, .semibold))
            .foregroundColor(Tokens.Colors.text)
            .frame(width: Tokens.Sizes.buttonHeightSm, height: Tokens.Sizes.buttonHeightSmall)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.button).fill(Tokens.Colors.control))
    }

    /// Until Reply and Allow once land (M9), a needs-you row's first button is the amber one
    /// (native plan Part A item 6). A blocked row has no primary.
    private func primaryKind(_ a: RowAction, _ s: Session) -> WKButtonKind {
        a == row.actions.first && s.state == .needsYou ? .accent : .secondary
    }

    private func moreTitle(_ m: MoreAction) -> String {
        switch m {
        case .copyAttach: Copy.copyAttachCommand
        case .copyResume: Copy.copyResumeCommand
        case .mute(let muted): muted ? Copy.unmutePings : Copy.mutePings
        case .openFolder: Copy.openFolderInFinder
        }
    }
}

/// A done, idle or working row (`m2`): one line, the age on the right.
struct CompactRowView: View {
    @ObservedObject var model: AppModel
    let row: SessionRow
    let animatePulse: Bool

    var body: some View {
        let s = row.session
        HStack(alignment: .center, spacing: 8) {
            StateGlyphView(state: s.state, animate: animatePulse)
                .frame(width: 14)
            FolderMissionText(folder: row.folder, mission: row.mission, size: Tokens.TypeScale.body)
                .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 4) {
                if let age = row.age {
                    Text(age)
                        .font(WKFont.ui(Tokens.TypeScale.meta))
                        .foregroundColor(ageColor(row.ageTone))
                }
                if s.muted {
                    StrokeIcon(IconPaths.bellSlash, box: 16, size: 11, lineWidth: 1.5, color: Tokens.Colors.textDim)
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(RowBackground(selected: model.selectedSessionID == s.sid))
        .contentShape(Rectangle())
        .onTapGesture { model.openDetail(sid: s.sid) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.voiceOver)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { model.openDetail(sid: s.sid) }
    }
}

// MARK: Footer (m2)

struct SessionsFooter: View {
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                if model.agentReachable, let ping = Presentation.nextPing(model.snapshot.signals) {
                    StrokeIcon(IconPaths.bell, box: 16, size: 13, lineWidth: 1.5, color: Tokens.Colors.textMuted)
                    nextPingText(ping)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
                if !model.isPaused && model.agentReachable {
                    Button(Copy.pauseOneHour) { Task { await model.pauseOneHour() } }
                        .buttonStyle(WKButtonStyle(.outline, height: Tokens.Sizes.buttonHeightXs, fontSize: Tokens.TypeScale.meta, horizontalPadding: 10))
                }
            }
            .font(WKFont.ui(Tokens.TypeScale.bodySmall))
            .foregroundColor(Tokens.Colors.textMuted)
            HStack {
                Button(Copy.openInTerminal) { model.openInTerminal() }
                    .buttonStyle(WKButtonStyle(.link, height: nil))
                Spacer(minLength: 0)
                Text(Copy.opensThisMenu(Tokens.Shortcuts.openMenu))
                    .font(WKFont.ui(Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textDim)
            }
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 10)
        .padding(.bottom, 12)
        .overlay(alignment: .top) { Divider1() }
        .padding(.top, 8)
    }

    private func nextPingText(_ ping: ScheduledRow) -> Text {
        Text("Next ping ")
            + Text(Format.clock(epoch: ping.at, timeZone: model.timeZone)).foregroundColor(Tokens.Colors.text)
            + Text(" · \(Format.clean(ping.folder))")
    }
}

// MARK: Nothing running (m5)

struct NothingRunningView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                AnchorIcon(size: 16)
                Text(Copy.appName)
                    .font(WKFont.ui(Tokens.TypeScale.rowTitle, .semibold))
                    .foregroundColor(Tokens.Colors.text)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)

            let cards = model.cards
            if !cards.isEmpty {
                CardsView(model: model, cards: cards)
                    .padding(.horizontal, 10)
            }

            VStack(spacing: 8) {
                AnchorIcon(size: 40, color: Tokens.Colors.chartBar, lineWidth: 1)
                Text(Copy.nothingRunningTitle)
                    .font(WKFont.ui(Tokens.TypeScale.popoverTitle, .semibold))
                    .foregroundColor(Tokens.Colors.text)
                (Text(Copy.nothingRunningStart + " ")
                    + Text(Copy.nothingRunningCommand).font(WKFont.mono(Tokens.TypeScale.bodySmall)).foregroundColor(Tokens.Colors.text)
                    + Text(" " + Copy.nothingRunningRest))
                    .font(WKFont.ui(Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textMuted)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 20)
            .padding(.top, 26)
            .padding(.bottom, 24)

            HStack {
                Text(Copy.closedToday(model.todayClosedCount))
                    .foregroundColor(Tokens.Colors.textMuted)
                Spacer(minLength: 0)
                Button(Copy.tabLogbook) { model.switchTab(.logbook) }
                    .buttonStyle(WKButtonStyle(.link, height: nil))
            }
            .font(WKFont.ui(Tokens.TypeScale.bodySmall))
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .overlay(alignment: .top) { Divider1() }
        }
    }
}
