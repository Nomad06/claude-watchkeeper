import SwiftUI

public struct SessionsView: View {
    @ObservedObject public var model: AppModel
    public var animatePulse: Bool

    public init(model: AppModel, animatePulse: Bool = true) {
        self.model = model
        self.animatePulse = animatePulse
    }

    private var waitingSessions: [Session] {
        model.snapshot.sessions.filter { $0.group == 1 }
    }

    private var doneSessions: [Session] {
        model.snapshot.sessions.filter { $0.group == 2 }
    }

    private var activeSessions: [Session] {
        model.snapshot.sessions.filter { $0.group == 3 || $0.group == 4 }
    }

    public var body: some View {
        if model.snapshot.sessions.isEmpty {
            emptyState
        } else {
            VStack(alignment: .leading, spacing: 12) {
                if !waitingSessions.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionHeaderLabel("Needs attention", count: waitingSessions.count)
                        ForEach(waitingSessions) { session in
                            WaitingSessionCard(
                                session: session,
                                now: model.now,
                                isSelected: model.selectedSessionID == session.sid,
                                animatePulse: animatePulse,
                                onSelect: { model.openDetail(sid: session.sid) },
                                onJump: { Task { await model.jump(sid: session.sid) } },
                                onAllowOnce: { Task { await model.answerPermission(sid: session.sid, choice: "allow_once", via: "app") } },
                                onDeny: { Task { await model.answerPermission(sid: session.sid, choice: "deny", via: "app") } },
                                onCopyAttach: { Task { await model.copyAttachCommand(session: session) } },
                                onCopyResume: { Task { await model.copyResumeCommand(session: session) } },
                                onToggleMute: { Task { await model.toggleMute(sid: session.sid, currentMuted: session.muted) } },
                                onOpenFinder: { model.openFolderInFinder(session.cwd) }
                            )
                        }
                    }
                }

                if !doneSessions.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        SectionHeaderLabel("Done", count: doneSessions.count)
                        ForEach(doneSessions) { session in
                            CompactSessionRow(
                                session: session,
                                now: model.now,
                                isSelected: model.selectedSessionID == session.sid,
                                animatePulse: animatePulse,
                                onSelect: { model.openDetail(sid: session.sid) },
                                onJump: { Task { await model.jump(sid: session.sid) } },
                                onCopyAttach: { Task { await model.copyAttachCommand(session: session) } },
                                onCopyResume: { Task { await model.copyResumeCommand(session: session) } },
                                onToggleMute: { Task { await model.toggleMute(sid: session.sid, currentMuted: session.muted) } },
                                onOpenFinder: { model.openFolderInFinder(session.cwd) }
                            )
                        }
                    }
                }

                if !activeSessions.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        SectionHeaderLabel("Running & idle", count: activeSessions.count)
                        ForEach(activeSessions) { session in
                            CompactSessionRow(
                                session: session,
                                now: model.now,
                                isSelected: model.selectedSessionID == session.sid,
                                animatePulse: animatePulse,
                                onSelect: { model.openDetail(sid: session.sid) },
                                onJump: { Task { await model.jump(sid: session.sid) } },
                                onCopyAttach: { Task { await model.copyAttachCommand(session: session) } },
                                onCopyResume: { Task { await model.copyResumeCommand(session: session) } },
                                onToggleMute: { Task { await model.toggleMute(sid: session.sid, currentMuted: session.muted) } },
                                onOpenFinder: { model.openFolderInFinder(session.cwd) }
                            )
                        }
                    }
                }

                if model.snapshot.truncated == true {
                    HStack(spacing: 6) {
                        Image(systemName: "ellipsis.circle")
                            .font(.system(size: Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                        Text("Showing most urgent sessions")
                            .font(.system(size: Tokens.TypeScale.meta))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                    .padding(.top, 2)
                }
            }
        }
    }

    private var emptyState: some View {
        VStack(spacing: 10) {
            AnchorIcon(size: 28, color: Tokens.Colors.disabledIcon)
            Text("No open Claude Code sessions")
                .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)
            Text("Open sessions appear here automatically when Claude Code is running or waiting on you.")
                .font(.system(size: Tokens.TypeScale.bodySmall))
                .foregroundColor(Tokens.Colors.textMuted)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 290)
            WKActionButton("Open in Terminal", systemImage: "terminal", kind: .secondary) {
                model.openInTerminal()
            }
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 28)
        .padding(.horizontal, 16)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.divider, lineWidth: 1)
        )
    }
}

private struct WaitingSessionCard: View {
    let session: Session
    let now: Int64
    let isSelected: Bool
    let animatePulse: Bool
    let onSelect: () -> Void
    let onJump: () -> Void
    let onAllowOnce: () -> Void
    let onDeny: () -> Void
    let onCopyAttach: () -> Void
    let onCopyResume: () -> Void
    let onToggleMute: () -> Void
    let onOpenFinder: () -> Void

    @State private var hovered = false

    private var ageText: String? {
        session.since.map { Format.age(seconds: now - $0) }
    }

    private var primaryLine: String {
        let m = Format.clean(session.mission)
        return m.isEmpty ? Format.clean(session.reason) : m
    }

    private var secondaryLine: String? {
        if let q = session.question, !q.isEmpty {
            return Format.clean(q)
        }
        if let p = session.permission {
            return "\(p.tool): \(Format.clean(p.input))"
        }
        let r = Format.clean(session.reason)
        return r.isEmpty || r == primaryLine ? nil : r
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button(action: onSelect) {
                VStack(alignment: .leading, spacing: 5) {
                    HStack(spacing: 7) {
                        StateGlyphView(state: session.state, animate: animatePulse)
                        Text(Format.clean(session.folder))
                            .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                            .foregroundColor(Tokens.Colors.text)
                            .lineLimit(1)
                        StateChip(state: session.state)
                        Spacer(minLength: 4)
                        if let ageText {
                            Text(ageText)
                                .font(.system(size: Tokens.TypeScale.meta, weight: .medium).monospacedDigit())
                                .foregroundColor(session.stale ? Tokens.Colors.stateStale : Tokens.Colors.textMuted)
                        }
                        if session.muted {
                            Image(systemName: "bell.slash.fill")
                                .font(.system(size: 10.5))
                                .foregroundColor(Tokens.Colors.textDim)
                                .accessibilityLabel("Pings muted")
                        }
                    }

                    if !primaryLine.isEmpty {
                        Text(primaryLine)
                            .font(.system(size: Tokens.TypeScale.body))
                            .foregroundColor(Tokens.Colors.textSecondary)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }

                    if let secondaryLine {
                        Text(secondaryLine)
                            .font(.system(size: Tokens.TypeScale.bodySmall))
                            .foregroundColor(Tokens.Colors.textMuted)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            HStack(spacing: 8) {
                if session.capabilities.jump != nil {
                    WKActionButton("Jump to terminal", systemImage: "arrow.up.forward.app", kind: .accent, action: onJump)
                } else {
                    WKActionButton("Copy attach command", systemImage: "doc.on.doc", kind: .secondary, action: onCopyAttach)
                }

                if session.permission != nil && session.capabilities.answer {
                    WKActionButton("Allow", systemImage: "checkmark", kind: .accent, action: onAllowOnce)
                    WKActionButton("Deny", systemImage: "xmark", kind: .danger, action: onDeny)
                } else if session.permission != nil {
                    WKActionButton("Details", kind: .secondary, action: onSelect)
                } else if session.state == .blocked {
                    WKActionButton(
                        session.muted ? "Unmute pings" : "Mute pings",
                        systemImage: session.muted ? "bell" : "bell.slash",
                        kind: .secondary,
                        action: onToggleMute
                    )
                }

                Spacer()
                SessionMoreMenu(
                    session: session,
                    onCopyAttach: onCopyAttach,
                    onCopyResume: onCopyResume,
                    onToggleMute: onToggleMute,
                    onOpenFinder: onOpenFinder
                )
            }
        }
        .padding(12)
        .background(hovered ? Tokens.Colors.rowSelected : Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.row)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.row)
                .stroke(
                    isSelected ? Tokens.Colors.accent.opacity(0.6) : Tokens.Colors.border.opacity(0.7),
                    lineWidth: isSelected ? 1.5 : 1
                )
        )
        .onHover { hovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Format.voiceOverRow(session: session, now: now))
    }
}

private struct CompactSessionRow: View {
    let session: Session
    let now: Int64
    let isSelected: Bool
    let animatePulse: Bool
    let onSelect: () -> Void
    let onJump: () -> Void
    let onCopyAttach: () -> Void
    let onCopyResume: () -> Void
    let onToggleMute: () -> Void
    let onOpenFinder: () -> Void

    @State private var hovered = false

    private var ageText: String? {
        session.since.map { Format.age(seconds: now - $0) }
    }

    var body: some View {
        HStack(spacing: 8) {
            Button(action: onSelect) {
                HStack(spacing: 8) {
                    StateGlyphView(state: session.state, animate: animatePulse)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(Format.clean(session.folder))
                                .font(.system(size: Tokens.TypeScale.rowTitle, weight: .medium))
                                .foregroundColor(Tokens.Colors.text)
                                .lineLimit(1)
                            if let term = session.terminal?.label, !term.isEmpty {
                                Text(term)
                                    .font(.system(size: Tokens.TypeScale.sectionLabel))
                                    .foregroundColor(Tokens.Colors.textDim)
                                    .lineLimit(1)
                            }
                        }
                        let mission = Format.clean(session.mission)
                        if !mission.isEmpty {
                            Text(mission)
                                .font(.system(size: Tokens.TypeScale.bodySmall))
                                .foregroundColor(Tokens.Colors.textMuted)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 4)
                    if let ageText {
                        Text(ageText)
                            .font(.system(size: Tokens.TypeScale.meta).monospacedDigit())
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                    if session.muted {
                        Image(systemName: "bell.slash.fill")
                            .font(.system(size: 10.5))
                            .foregroundColor(Tokens.Colors.textDim)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            SessionMoreMenu(
                session: session,
                onCopyAttach: onCopyAttach,
                onCopyResume: onCopyResume,
                onToggleMute: onToggleMute,
                onOpenFinder: onOpenFinder,
                onJump: session.capabilities.jump != nil ? onJump : nil
            )
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(hovered ? Tokens.Colors.rowSelected : Tokens.Colors.surface.opacity(0.7))
        .cornerRadius(Tokens.Radii.row)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.row)
                .stroke(isSelected ? Tokens.Colors.accent.opacity(0.6) : Color.clear, lineWidth: 1.5)
        )
        .onHover { hovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Format.voiceOverRow(session: session, now: now))
    }
}

private struct SessionMoreMenu: View {
    let session: Session
    let onCopyAttach: () -> Void
    let onCopyResume: () -> Void
    let onToggleMute: () -> Void
    let onOpenFinder: () -> Void
    var onJump: (() -> Void)? = nil
    @Environment(\.watchkeeperIsSnapshot) private var isSnapshot

    private var moreBadge: some View {
        Image(systemName: "ellipsis")
            .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
            .foregroundColor(Tokens.Colors.textMuted)
            .frame(width: 26, height: Tokens.Sizes.buttonHeightXs)
            .background(Tokens.Colors.rowSelected)
            .cornerRadius(Tokens.Radii.button)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.button)
                    .stroke(Tokens.Colors.border, lineWidth: 1)
            )
    }

    var body: some View {
        if isSnapshot {
            moreBadge
                .accessibilityLabel("More actions for \(session.folder)")
        } else {
            Menu {
                if let onJump {
                    Button("Jump to terminal", action: onJump)
                    Divider()
                }
                Button("Copy attach command", action: onCopyAttach)
                Button("Copy resume command", action: onCopyResume)
                Button(session.muted ? "Unmute pings" : "Mute pings", action: onToggleMute)
                Divider()
                Button("Open folder in Finder", action: onOpenFinder)
            } label: {
                moreBadge
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .accessibilityLabel("More actions for \(session.folder)")
        }
    }
}
