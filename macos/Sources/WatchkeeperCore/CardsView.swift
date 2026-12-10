import SwiftUI

/// The `m5` cards above the session list: agent down, problems, a settings notice, paused,
/// daily limit and quiet hours.
struct CardsView: View {
    @ObservedObject var model: AppModel
    let cards: [PanelCard]

    var body: some View {
        VStack(spacing: 8) {
            ForEach(Array(cards.enumerated()), id: \.offset) { _, card in
                cardView(card)
            }
        }
    }

    @ViewBuilder
    private func cardView(_ card: PanelCard) -> some View {
        switch card {
        case .agentDown:
            DangerCard(title: Copy.agentDownTitle, detail: Copy.agentDownDetail) {
                Button(Copy.copyCommand) { model.copyCommand(Copy.agentKickstart) }
                    .buttonStyle(smallButton(.accent))
                Button(Copy.tryAgain) { Task { await model.reconnect() } }
                    .buttonStyle(smallButton(.danger))
            }
        case .problem(let p):
            if p.isError {
                DangerCard(title: Format.clean(p.title), detail: Format.clean(p.detail)) {
                    ForEach(Array(Presentation.problemButtons(p).enumerated()), id: \.offset) { i, b in
                        problemButton(b, kind: i == 0 ? .accent : .danger)
                    }
                }
            } else {
                InfoCard(problem: p, model: model)
            }
        case .notice(let n):
            NoticeCard(notice: n, model: model)
        case .paused(let until, let left):
            HStack(spacing: 10) {
                StrokeIcon(IconPaths.bellSlash, box: 16, size: 16, lineWidth: 1.5, color: Tokens.Colors.accent)
                VStack(alignment: .leading, spacing: 0) {
                    Text(Copy.pausedUntil(until))
                        .font(WKFont.ui(Tokens.TypeScale.body, .semibold))
                        .foregroundColor(Tokens.Colors.text)
                    Text(Copy.noPingsFor(left))
                        .font(WKFont.ui(Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textMuted)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Button(Copy.resume) { Task { await model.resumePings() } }
                    .buttonStyle(smallButton(.accent))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.pausedSurface))
        case .dailyLimit(let max):
            VStack(alignment: .leading, spacing: 2) {
                CapsLabel(Copy.afterPingsToday(max), size: Tokens.TypeScale.sectionLabel, trackingEm: Tokens.TypeScale.cardLabelTrackingEm, color: Tokens.Colors.textDim)
                Text(Copy.dailyLimitTitle)
                    .font(WKFont.ui(Tokens.TypeScale.body, .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Text(Copy.dailyLimitDetail)
                    .font(WKFont.ui(Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.row)
                    .strokeBorder(Tokens.Colors.control, style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
            )
        case .quiet(let until, let catchup, let canNotify):
            VStack(spacing: 8) {
                HStack(alignment: .top, spacing: 10) {
                    StrokeIcon(IconPaths.moon, box: 16, size: 16, lineWidth: 1.5, color: Tokens.Colors.quietIcon)
                        .padding(.top, 2)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(Copy.quietUntil(until))
                            .font(WKFont.ui(Tokens.TypeScale.body, .semibold))
                            .foregroundColor(Tokens.Colors.text)
                        if let catchup {
                            Text(catchup)
                                .font(WKFont.ui(Tokens.TypeScale.meta))
                                .foregroundColor(Tokens.Colors.textMuted)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.quietSurface))
                HStack(spacing: 6) {
                    if canNotify {
                        Button(Copy.notifyMeAnyway) { Task { await model.notifyAnyway() } }
                            .buttonStyle(smallButton(.secondary, fill: true))
                    }
                    Button(Copy.changeHours) { model.showNotice(.quietHours) }
                        .buttonStyle(smallButton(.secondary, fill: true))
                }
            }
        }
    }

    @ViewBuilder
    private func problemButton(_ b: Presentation.ProblemButton, kind: WKButtonKind) -> some View {
        switch b {
        case .copyCommand(let cmd):
            Button(Copy.copyCommand) { model.copyCommand(cmd) }.buttonStyle(smallButton(kind))
        case .runChecks:
            Button(Copy.runChecks) { Task { await model.runChecks() } }.buttonStyle(smallButton(kind))
        case .connectSlack:
            Button(Copy.connectSlackAgain) { model.showNotice(.slack) }.buttonStyle(smallButton(kind))
        }
    }
}

func smallButton(_ kind: WKButtonKind, fill: Bool = false) -> WKButtonStyle {
    WKButtonStyle(kind, fontSize: Tokens.TypeScale.meta, horizontalPadding: 10, fill: fill)
}

/// The red needs-fixing card (`m5`): `!` badge, title, detail, then its buttons.
struct DangerCard<Buttons: View>: View {
    let title: String
    let detail: String
    @ViewBuilder let buttons: () -> Buttons

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 10) {
                BadgeGlyph(Tokens.Glyphs.needsFixing, color: Tokens.Colors.danger)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(WKFont.ui(Tokens.TypeScale.body, .semibold))
                        .foregroundColor(Tokens.Colors.text)
                    Text(detail)
                        .font(WKFont.ui(Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.dangerTextMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack(spacing: 6) { buttons() }
                .padding(.leading, 28)
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.dangerSurface))
        .accessibilityElement(children: .contain)
    }
}

/// A warn or info problem (`m5` grey `i`): it doesn't turn the icon red, and its action, if
/// any, is one link after the detail.
struct InfoCard: View {
    let problem: Problem
    @ObservedObject var model: AppModel

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            BadgeGlyph("i", color: Tokens.Colors.chartBar)
            VStack(alignment: .leading, spacing: 2) {
                Text(Format.clean(problem.title))
                    .font(WKFont.ui(Tokens.TypeScale.body, .semibold))
                    .foregroundColor(Tokens.Colors.text)
                detail
                    .font(WKFont.ui(Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .tint(Tokens.Colors.accent)
                    .environment(\.openURL, OpenURLAction { _ in
                        run()
                        return .handled
                    })
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.surface))
    }

    private var link: Presentation.ProblemButton? {
        Presentation.problemButtons(problem).first
    }

    private var detail: Text {
        let base = Format.clean(problem.detail)
        guard let link else { return Text(base) }
        let word: String = switch link {
        case .copyCommand: Copy.copyCommand
        case .runChecks: Copy.runChecks
        case .connectSlack: Copy.connectSlackAgain
        }
        var attr = AttributedString(word)
        attr.link = URL(string: "watchkeeper-action:run")
        attr.foregroundColor = Tokens.Colors.accent
        return Text(base + " ") + Text(attr)
    }

    private func run() {
        switch link {
        case .copyCommand(let cmd): model.copyCommand(cmd)
        case .runChecks: Task { await model.runChecks() }
        case .connectSlack: model.showNotice(.slack)
        case nil: break
        }
    }
}

/// Where Settings… leads until the settings window exists (M5): the command that changes it.
struct NoticeCard: View {
    let notice: SettingsNotice
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(notice.title)
                    .font(WKFont.ui(Tokens.TypeScale.body, .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Text(notice.detail)
                    .font(WKFont.ui(Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(notice.command)
                .font(WKFont.mono(Tokens.TypeScale.meta))
                .foregroundColor(Tokens.Colors.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.codeBlock))
                .overlay(RoundedRectangle(cornerRadius: Tokens.Radii.row).strokeBorder(Tokens.Colors.divider, lineWidth: 1))
            HStack(spacing: 6) {
                Button(Copy.copyCommand) { model.copyCommand(notice.command) }
                    .buttonStyle(smallButton(.accent))
                Button(Copy.close) { model.dismissNotice() }
                    .buttonStyle(smallButton(.secondary))
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.row).fill(Tokens.Colors.surface))
    }
}
