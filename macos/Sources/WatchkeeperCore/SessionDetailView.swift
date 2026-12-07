import SwiftUI

/// One session (`m3a`), or its permission prompt (`m3b`). Until M9 there is no reply box and no
/// Allow once, Always allow or Deny (rule 3): a permission prompt offers the terminal instead.
struct SessionDetailView: View {
    @ObservedObject var model: AppModel
    let session: Session

    var body: some View {
        let d = Presentation.detail(session, now: model.now, timeZone: model.timeZone)
        VStack(alignment: .leading, spacing: 0) {
            topBar(d)
            head(d)
            if d.isPermission {
                permissionBody(d)
            } else {
                sessionBody(d)
            }
        }
    }

    private func topBar(_ d: DetailModel) -> some View {
        HStack {
            Button {
                model.route = .sessions
            } label: {
                HStack(spacing: 4) {
                    StrokeIcon(IconPaths.chevron(left: true), box: 24, size: 14, lineWidth: 2.2, color: Tokens.Colors.textMuted)
                    Text(Copy.backToSessions)
                        .font(WKFont.ui(Tokens.TypeScale.bodySmall, .medium))
                        .foregroundColor(Tokens.Colors.textMuted)
                }
                .contentShape(Rectangle())
                .reportsFocus()
            }
            .buttonStyle(.plain)
            Spacer(minLength: 8)
            if let label = d.terminalLabel {
                Text(label)
                    .font(WKFont.ui(Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .overlay(alignment: .bottom) { Divider1() }
    }

    private func head(_ d: DetailModel) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                StateGlyphView(state: d.chipState, size: 10, animate: false)
                Text(d.chip)
            }
            .font(WKFont.ui(Tokens.TypeScale.meta, .semibold))
            .foregroundColor(d.chipState.color)
            .padding(.horizontal, 9)
            .padding(.vertical, 3)
            .background(Capsule().fill(chipBackground(d.chipState)))
            Text(Format.clean(session.folder))
                .font(WKFont.ui(Tokens.TypeScale.detailTitle, .semibold))
                .tracking(-0.01 * Tokens.TypeScale.detailTitle)
                .foregroundColor(Tokens.Colors.text)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            let mission = Format.clean(session.mission)
            if !mission.isEmpty {
                Text(mission)
                    .font(WKFont.ui(Tokens.TypeScale.rowTitle))
                    .foregroundColor(Tokens.Colors.textMuted)
                    .lineLimit(2)
            }
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 14)
        .padding(.bottom, 6)
    }

    private func chipBackground(_ state: SessionState) -> Color {
        switch state {
        case .needsYou, .blocked: Tokens.Colors.chipNeedsYou
        case .done: Tokens.Colors.chipDone
        case .idle, .working: Tokens.Colors.surface
        }
    }

    // MARK: m3a

    @ViewBuilder
    private func sessionBody(_ d: DetailModel) -> some View {
        if d.cardText != nil || d.cardNext != nil {
            VStack(alignment: .leading, spacing: 6) {
                if let label = d.cardLabel {
                    CapsLabel.card(label)
                }
                if let text = d.cardText {
                    // Native plan Part A item 7: the card shows up to 4 lines.
                    Text(text)
                        .font(WKFont.ui(Tokens.TypeScale.rowTitle))
                        .lineSpacing(3)
                        .foregroundColor(Tokens.Colors.text)
                        .lineLimit(4)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let next = d.cardNext {
                    Text(Copy.next(next))
                        .font(WKFont.ui(Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textDim)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.card).fill(Tokens.Colors.surface))
            .padding(.horizontal, Tokens.Sizes.popoverPadding)
            .padding(.top, 8)
        }

        ColumnGrid(d.actions, columns: 2, spacing: 6) { a in
            Button(actionTitle(a)) { model.perform(a, on: session) }
                .buttonStyle(WKButtonStyle(.secondary, height: Tokens.Sizes.buttonHeight, fill: true))
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 14)

        if !d.pingTiles.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                CapsLabel.card(Copy.pingsLabel)
                ColumnGrid(d.pingTiles.indices.map { $0 }, columns: 3, spacing: 6) { i in
                    pingTile(d.pingTiles[i])
                }
            }
            .padding(.horizontal, Tokens.Sizes.popoverPadding)
            .padding(.top, 16)
        }

        if let h = Presentation.history(model.detailHistory, now: model.now, timeZone: model.timeZone) {
            VStack(alignment: .leading, spacing: 6) {
                CapsLabel.card(h.since)
                GeometryReader { g in
                    let total = max(1, h.parts.reduce(0) { $0 + $1.seconds })
                    HStack(spacing: 0) {
                        ForEach(h.parts.indices, id: \.self) { i in
                            Rectangle()
                                .fill(historyColor(h.parts[i].state))
                                .frame(width: g.size.width * CGFloat(h.parts[i].seconds) / CGFloat(total))
                        }
                    }
                }
                .frame(height: 8)
                .clipShape(RoundedRectangle(cornerRadius: Tokens.Radii.bar))
                .accessibilityHidden(true)
                HStack {
                    ForEach(h.legend.indices, id: \.self) { i in
                        if i > 0 { Spacer(minLength: 8) }
                        Text(h.legend[i])
                    }
                }
                .font(WKFont.ui(Tokens.TypeScale.meta))
                .foregroundColor(Tokens.Colors.textMuted)
            }
            .padding(.horizontal, Tokens.Sizes.popoverPadding)
            .padding(.top, 16)
        }
        Color.clear.frame(height: 16)
    }

    private func pingTile(_ t: PingTile) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(t.title)
                .font(WKFont.ui(Tokens.TypeScale.bodySmall, .semibold))
                .foregroundColor(t.sent ? Tokens.Colors.stateDone : Tokens.Colors.text)
            Text(t.meta)
                .font(WKFont.ui(Tokens.TypeScale.cardLabel))
                .foregroundColor(Tokens.Colors.textDim)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.pill).fill(t.sent ? Tokens.Colors.surface : .clear))
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.pill)
                .strokeBorder(t.sent ? .clear : Tokens.Colors.control, style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
        )
    }

    private func historyColor(_ state: String) -> Color {
        SessionState(rawValue: state)?.color ?? Tokens.Colors.textDim
    }

    private func actionTitle(_ a: DetailAction) -> String {
        switch a {
        case .jump: Copy.jumpToTerminal
        case .mute(let muted): muted ? Copy.unmutePings : Copy.mutePings
        case .copyAttach: Copy.copyAttachCommand
        case .copyResume: Copy.copyResumeCommand
        }
    }

    // MARK: m3b

    @ViewBuilder
    private func permissionBody(_ d: DetailModel) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            CapsLabel.card(Copy.claudeWantsToRun)
            VStack(alignment: .leading, spacing: 3) {
                commandText(d)
                    .font(WKFont.mono(Tokens.TypeScale.body))
                    .fixedSize(horizontal: false, vertical: true)
                if let folder = d.commandFolder {
                    Text(Copy.inFolder(folder))
                        .font(WKFont.ui(Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textDim)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.codeBlock))
            .overlay(RoundedRectangle(cornerRadius: Tokens.Radii.row).strokeBorder(Tokens.Colors.divider, lineWidth: 1))
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 8)

        if let why = d.why {
            VStack(alignment: .leading, spacing: 4) {
                CapsLabel.card(Copy.whyFromLastReply)
                Text(why)
                    .font(WKFont.ui(Tokens.TypeScale.rowTitle))
                    .lineSpacing(3)
                    .foregroundColor(Tokens.Colors.text)
                    .lineLimit(4)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.card).fill(Tokens.Colors.surface))
            .padding(.horizontal, Tokens.Sizes.popoverPadding)
            .padding(.top, 12)
        }

        if let a = d.permissionAction {
            Button(a == .jump ? Copy.jumpToTerminalInstead : Copy.copyAttachCommand) { model.perform(a, on: session) }
                .buttonStyle(WKButtonStyle(.link, height: Tokens.Sizes.buttonHeightMd, fontSize: Tokens.TypeScale.body, fill: true))
                .padding(.horizontal, Tokens.Sizes.popoverPadding)
                .padding(.top, 16)
        }
        Color.clear.frame(height: 16)
    }

    private func commandText(_ d: DetailModel) -> Text {
        let input = Text(d.commandInput.flatMap { $0.isEmpty ? nil : $0 } ?? Copy.permissionUnknown)
            .foregroundColor(Tokens.Colors.text)
        guard let tool = d.commandTool, !tool.isEmpty else { return input }
        return Text(tool).foregroundColor(Tokens.Colors.stateWorking) + Text("  ") + input
    }
}
