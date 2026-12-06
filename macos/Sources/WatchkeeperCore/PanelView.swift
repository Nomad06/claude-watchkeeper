import SwiftUI

public struct PanelView: View {
    @ObservedObject public var model: AppModel
    public var maxListHeight: CGFloat
    public var animatePulse: Bool
    public var scrollable: Bool

    public init(
        model: AppModel,
        maxListHeight: CGFloat = 520,
        animatePulse: Bool = true,
        scrollable: Bool = true
    ) {
        self.model = model
        self.maxListHeight = maxListHeight
        self.animatePulse = animatePulse
        self.scrollable = scrollable
    }

    private var activeTab: PanelTab {
        switch model.route {
        case .logbook: .logbook
        case .sessions, .detail: .sessions
        }
    }

    public var body: some View {
        VStack(spacing: 0) {
            headerBar
            bannersSection
            if scrollable {
                ScrollView(.vertical, showsIndicators: true) {
                    panelBody
                }
                .frame(maxHeight: maxListHeight)
            } else {
                panelBody
            }

            if let toast = model.toast {
                Text(toast)
                    .font(.system(size: Tokens.TypeScale.bodySmall, weight: .medium))
                    .foregroundColor(Tokens.Colors.text)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(Tokens.Colors.control)
                    .cornerRadius(Tokens.Radii.pill)
                    .padding(.bottom, 8)
                    .accessibilityAddTraits(.isStaticText)
            }

            footerBar
        }
        .frame(width: Tokens.Sizes.popoverWidth)
        .background(Tokens.Colors.popover)
        .cornerRadius(Tokens.Radii.popover)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.popover)
                .stroke(Tokens.Colors.border, lineWidth: 1)
        )
        .preferredColorScheme(.dark)
    }

    private var panelBody: some View {
        VStack(alignment: .leading, spacing: 12) {
            switch model.route {
            case .sessions:
                SessionsView(model: model, animatePulse: animatePulse)
            case .detail(let sid):
                if let session = model.snapshot.sessions.first(where: { $0.sid == sid }) {
                    SessionDetailView(model: model, session: session, animatePulse: animatePulse)
                } else {
                    SessionsView(model: model, animatePulse: animatePulse)
                }
            case .logbook:
                LogbookView(model: model)
            }
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.vertical, 12)
    }

    private var headerBar: some View {
        VStack(spacing: 10) {
            HStack(spacing: 8) {
                AnchorIcon(size: 15, color: Tokens.Colors.accent)
                Text("Watchkeeper")
                    .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                Spacer()
                Button {
                    Task { await model.refreshNow() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: Tokens.TypeScale.bodySmall, weight: .medium))
                        .foregroundColor(Tokens.Colors.textMuted)
                        .frame(width: 26, height: 26)
                        .background(Tokens.Colors.surface)
                        .cornerRadius(Tokens.Radii.button)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Refresh sessions")

                Button {
                    model.onOpenSettings?()
                } label: {
                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: Tokens.TypeScale.bodySmall, weight: .medium))
                        .foregroundColor(Tokens.Colors.textMuted)
                        .frame(width: 26, height: 26)
                        .background(Tokens.Colors.surface)
                        .cornerRadius(Tokens.Radii.button)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Settings")
            }

            if case .detail = model.route {
                EmptyView()
            } else {
                HStack(spacing: 6) {
                    tabButton(.sessions, title: "Sessions", badge: model.waitingCount > 0 ? model.waitingCount : nil, highlight: true)
                    tabButton(.logbook, title: "Logbook", badge: model.todayClosedCount > 0 ? model.todayClosedCount : nil, highlight: false)
                }
                .padding(3)
                .background(Tokens.Colors.sidebar)
                .cornerRadius(Tokens.Radii.pill)
            }
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 14)
        .padding(.bottom, 10)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Tokens.Colors.divider).frame(height: 1)
        }
    }

    private func tabButton(_ tab: PanelTab, title: String, badge: Int?, highlight: Bool) -> some View {
        let isSelected = activeTab == tab
        return Button {
            model.switchTab(tab)
        } label: {
            HStack(spacing: 6) {
                Text(title)
                    .font(.system(size: Tokens.TypeScale.bodySmall, weight: isSelected ? .semibold : .medium))
                    .foregroundColor(isSelected ? Tokens.Colors.text : Tokens.Colors.textMuted)
                if let badge {
                    Text("\(badge)")
                        .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold).monospacedDigit())
                        .foregroundColor(highlight ? Tokens.Colors.onAccent : Tokens.Colors.textMuted)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1)
                        .background(highlight ? Tokens.Colors.accent : Tokens.Colors.surface)
                        .cornerRadius(Tokens.Radii.chip)
                }
            }
            .frame(maxWidth: .infinity)
            .frame(height: 26)
            .background(isSelected ? Tokens.Colors.control : Color.clear)
            .cornerRadius(Tokens.Radii.button)
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private var bannersSection: some View {
        VStack(spacing: 6) {
            if !model.agentReachable {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundColor(Tokens.Colors.stateBlocked)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Agent unreachable")
                            .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                            .foregroundColor(Tokens.Colors.dangerControlText)
                        Text("Watchkeeper couldn't reach agent.sock")
                            .font(.system(size: Tokens.TypeScale.sectionLabel))
                            .foregroundColor(Tokens.Colors.dangerTextMuted)
                    }
                    Spacer()
                    WKActionButton("Retry", kind: .danger, height: Tokens.Sizes.buttonHeightXs) {
                        Task { await model.loadSnapshot() }
                    }
                }
                .padding(10)
                .background(Tokens.Colors.dangerSurface)
                .cornerRadius(Tokens.Radii.strip)
                .overlay(
                    RoundedRectangle(cornerRadius: Tokens.Radii.strip)
                        .stroke(Tokens.Colors.danger.opacity(0.6), lineWidth: 1)
                )
            } else if !model.snapshot.problems.isEmpty {
                ForEach(model.snapshot.problems) { problem in
                    HStack(spacing: 8) {
                        Image(systemName: "exclamationmark.circle.fill")
                            .foregroundColor(Tokens.Colors.stateBlocked)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(Format.clean(problem.title))
                                .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                                .foregroundColor(Tokens.Colors.dangerControlText)
                            Text(Format.clean(problem.detail))
                                .font(.system(size: Tokens.TypeScale.sectionLabel))
                                .foregroundColor(Tokens.Colors.dangerTextMuted)
                                .lineLimit(2)
                        }
                        Spacer()
                        if let fix = problem.fixCommand, !fix.isEmpty {
                            WKActionButton("Copy fix", kind: .danger, height: Tokens.Sizes.buttonHeightXs) {
                                model.copyText(fix, feedback: "Copied fix command")
                            }
                        } else {
                            WKActionButton("Re-check", kind: .danger, height: Tokens.Sizes.buttonHeightXs) {
                                Task { await model.runDoctorChecks() }
                            }
                        }
                    }
                    .padding(10)
                    .background(Tokens.Colors.dangerSurface)
                    .cornerRadius(Tokens.Radii.strip)
                    .overlay(
                        RoundedRectangle(cornerRadius: Tokens.Radii.strip)
                            .stroke(Tokens.Colors.danger.opacity(0.55), lineWidth: 1)
                    )
                }
            }

            if let pausedUntil = model.snapshot.signals.pausedUntil, pausedUntil > model.now {
                HStack(spacing: 8) {
                    Image(systemName: "bell.slash.fill")
                        .foregroundColor(Tokens.Colors.accent)
                    Text("Pings paused until \(Format.clock(epoch: pausedUntil, timeZone: model.timeZone))")
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textSecondary)
                    Spacer()
                    WKActionButton("Resume", kind: .secondary, height: Tokens.Sizes.buttonHeightXs) {
                        Task { await model.resumePings() }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(Tokens.Colors.pausedSurface)
                .cornerRadius(Tokens.Radii.strip)
                .overlay(
                    RoundedRectangle(cornerRadius: Tokens.Radii.strip)
                        .stroke(Tokens.Colors.warningBorder, lineWidth: 1)
                )
            } else if let quietUntil = model.snapshot.signals.quietUntil, quietUntil > model.now {
                HStack(spacing: 8) {
                    Image(systemName: "moon.fill")
                        .foregroundColor(Tokens.Colors.quietIcon)
                    Text("Quiet hours until \(Format.clock(epoch: quietUntil, timeZone: model.timeZone))")
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textSecondary)
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(Tokens.Colors.quietSurface)
                .cornerRadius(Tokens.Radii.strip)
            }
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, (!model.agentReachable || !model.snapshot.problems.isEmpty || (model.snapshot.signals.pausedUntil ?? 0) > model.now || (model.snapshot.signals.quietUntil ?? 0) > model.now) ? 10 : 0)
    }

    private var footerBar: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 1) {
                Text(model.snapshot.signals.channelSummary)
                    .font(.system(size: Tokens.TypeScale.meta, weight: .medium))
                    .foregroundColor(Tokens.Colors.textMuted)
                if model.snapshot.signals.sentToday > 0 {
                    Text("\(model.snapshot.signals.sentToday)/\(model.snapshot.signals.dailyMax) pings today")
                        .font(.system(size: Tokens.TypeScale.sectionLabel))
                        .foregroundColor(Tokens.Colors.textDim)
                }
            }
            Spacer()
            if let pausedUntil = model.snapshot.signals.pausedUntil, pausedUntil > model.now {
                WKActionButton("Resume", systemImage: "bell", kind: .secondary, height: Tokens.Sizes.buttonHeightXs) {
                    Task { await model.resumePings() }
                }
            } else {
                WKActionButton("Pause 1h", systemImage: "bell.slash", kind: .secondary, height: Tokens.Sizes.buttonHeightXs) {
                    Task { await model.pauseOneHour() }
                }
            }
            WKActionButton("Terminal", systemImage: "terminal", kind: .secondary, height: Tokens.Sizes.buttonHeightXs) {
                model.openInTerminal()
            }
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.vertical, 10)
        .background(Tokens.Colors.sidebar)
        .overlay(alignment: .top) {
            Rectangle().fill(Tokens.Colors.divider).frame(height: 1)
        }
    }
}
