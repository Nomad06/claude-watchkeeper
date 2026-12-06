import SwiftUI

public struct SessionDetailView: View {
    @ObservedObject public var model: AppModel
    public let session: Session
    public var animatePulse: Bool

    @State private var replyDraft = ""
    @State private var confirmingReply = false
    @State private var denyReasonDraft = ""
    @State private var showingDenyComposer = false
    @State private var confirmingAlwaysAllow = false

    public init(model: AppModel, session: Session, animatePulse: Bool = true) {
        self.model = model
        self.session = session
        self.animatePulse = animatePulse
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            backHeader
            summaryCard
            if let perm = session.permission {
                permissionCard(perm)
            } else if let q = session.question, !q.isEmpty {
                questionCard(q)
            }
            if session.permission == nil && session.capabilities.reply {
                replyCard
            }
            historyCard
            if let pings = session.pings {
                pingsCard(pings)
            }
            if !model.detailTurns.isEmpty {
                transcriptCard
            }
            bottomActions
        }
    }

    private var backHeader: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Button {
                    model.switchTab(.sessions)
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                        Text("Sessions")
                            .font(.system(size: Tokens.TypeScale.bodySmall, weight: .medium))
                    }
                    .foregroundColor(Tokens.Colors.textMuted)
                }
                .buttonStyle(.plain)

                Spacer()
                StateChip(state: session.state)
                if let since = session.since {
                    Text(Format.age(seconds: model.now - since))
                        .font(.system(size: Tokens.TypeScale.meta, weight: .medium).monospacedDigit())
                        .foregroundColor(session.stale ? Tokens.Colors.stateStale : Tokens.Colors.textMuted)
                }
                if session.muted {
                    Image(systemName: "bell.slash.fill")
                        .font(.system(size: 11))
                        .foregroundColor(Tokens.Colors.textDim)
                }
            }

            HStack(spacing: 8) {
                StateGlyphView(state: session.state, size: 14, animate: animatePulse)
                Text(Format.clean(session.folder))
                    .font(.system(size: Tokens.TypeScale.detailTitle, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
                    .lineLimit(1)
            }
            if let label = session.terminal?.label, !label.isEmpty {
                Text(label)
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Tokens.Colors.textDim)
            }
        }
    }

    private var summaryCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            let mission = Format.clean(session.mission)
            if !mission.isEmpty {
                Text(mission)
                    .font(.system(size: Tokens.TypeScale.body, weight: .medium))
                    .foregroundColor(Tokens.Colors.text)
            }
            let reason = Format.clean(session.reason)
            if !reason.isEmpty {
                Text(reason)
                    .font(.system(size: Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textMuted)
            }
            if let next = session.next, !next.isEmpty {
                Text("Next: \(Format.clean(next))")
                    .font(.system(size: Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textSecondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.border, lineWidth: 1)
        )
    }

    private func permissionCard(_ perm: SessionPermission) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("PERMISSION NEEDED")
                    .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold))
                    .tracking(Tokens.TypeScale.sectionLabel * Tokens.TypeScale.sectionLabelTrackingEm)
                    .foregroundColor(Tokens.Colors.stateNeedsYou)
                Spacer()
                Text(perm.tool)
                    .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                    .foregroundColor(Tokens.Colors.text)
            }

            Text(Format.clean(perm.input))
                .font(.system(size: Tokens.TypeScale.meta, design: .monospaced))
                .foregroundColor(Tokens.Colors.textSecondary)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Tokens.Colors.codeBlock)
                .cornerRadius(Tokens.Radii.strip)
                .textSelection(.enabled)

            if let rule = perm.alwaysRule, !rule.isEmpty {
                Text("Rule: \(rule)")
                    .font(.system(size: Tokens.TypeScale.sectionLabel))
                    .foregroundColor(Tokens.Colors.textDim)
            }

            if session.capabilities.answer {
                let targetName = session.terminal?.label ?? session.terminal?.program ?? "terminal"
                VStack(alignment: .leading, spacing: 6) {
                    WKActionButton("Allow once", systemImage: "checkmark", kind: .accent, fullWidth: true) {
                        Task { await model.answerPermission(sid: session.sid, choice: "allow_once", via: "app") }
                    }
                    if let rule = perm.alwaysRule, !rule.isEmpty {
                        let ruleFile = perm.ruleFile ?? ".claude/settings.local.json"
                        if confirmingAlwaysAllow {
                            VStack(alignment: .leading, spacing: 6) {
                                Text("Add \(rule) to \(ruleFile) and allow?")
                                    .font(.system(size: Tokens.TypeScale.meta))
                                    .foregroundColor(Tokens.Colors.textSecondary)
                                HStack(spacing: 8) {
                                    WKActionButton("Confirm always allow", kind: .accent) {
                                        confirmingAlwaysAllow = false
                                        Task { await model.answerPermission(sid: session.sid, choice: "always_allow", via: "app") }
                                    }
                                    WKActionButton("Cancel", kind: .secondary) {
                                        confirmingAlwaysAllow = false
                                    }
                                }
                            }
                            .padding(8)
                            .background(Tokens.Colors.codeBlock)
                            .cornerRadius(Tokens.Radii.strip)
                        } else {
                            WKActionButton("Always allow in \(Format.clean(session.folder))", systemImage: "checkmark.shield", kind: .secondary, fullWidth: true) {
                                confirmingAlwaysAllow = true
                            }
                        }
                    }

                    if showingDenyComposer {
                        VStack(alignment: .leading, spacing: 6) {
                            TextField("Reason for Claude (optional)", text: $denyReasonDraft)
                                .textFieldStyle(.roundedBorder)
                                .font(.system(size: Tokens.TypeScale.bodySmall))
                            HStack(spacing: 8) {
                                WKActionButton("Confirm deny (\(targetName))", kind: .danger) {
                                    let reason = denyReasonDraft
                                    showingDenyComposer = false
                                    denyReasonDraft = ""
                                    Task { await model.answerPermission(sid: session.sid, choice: "deny", reason: reason, via: "app") }
                                }
                                WKActionButton("Cancel", kind: .secondary) {
                                    showingDenyComposer = false
                                }
                            }
                        }
                    } else {
                        WKActionButton("Deny and tell Claude why…", systemImage: "xmark", kind: .danger, fullWidth: true) {
                            showingDenyComposer = true
                        }
                    }
                }
            }

            if session.capabilities.jump != nil {
                WKActionButton("Jump to the terminal instead", systemImage: "arrow.up.forward.app", kind: session.capabilities.answer ? .secondary : .accent, fullWidth: true) {
                    Task { await model.jump(sid: session.sid) }
                }
            } else {
                WKActionButton("Copy attach command", systemImage: "doc.on.doc", kind: .secondary, fullWidth: true) {
                    Task { await model.copyAttachCommand(session: session) }
                }
            }
        }
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.warningBorder, lineWidth: 1)
        )
    }

    private var replyCard: some View {
        let targetName = session.terminal?.label ?? session.terminal?.program ?? "terminal"
        let trimmed = replyDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        return VStack(alignment: .leading, spacing: 8) {
            SectionHeaderLabel("Reply to \(targetName)")
            TextField("Type a reply to \(Format.clean(session.folder))…", text: $replyDraft, axis: .vertical)
                .lineLimit(2...5)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: Tokens.TypeScale.bodySmall))

            if confirmingReply && !trimmed.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Send to \(targetName): \"\(trimmed)\"")
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textSecondary)
                        .lineLimit(3)
                    HStack(spacing: 8) {
                        WKActionButton("Confirm send", systemImage: "paperplane.fill", kind: .accent) {
                            let payload = trimmed
                            confirmingReply = false
                            replyDraft = ""
                            Task { await model.sendReply(sid: session.sid, text: payload, via: "app") }
                        }
                        WKActionButton("Edit", kind: .secondary) {
                            confirmingReply = false
                        }
                    }
                }
                .padding(8)
                .background(Tokens.Colors.codeBlock)
                .cornerRadius(Tokens.Radii.strip)
            } else {
                HStack {
                    Text("Sends directly to \(targetName)")
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textDim)
                    Spacer()
                    WKActionButton("Send reply", systemImage: "paperplane", kind: .accent) {
                        if !trimmed.isEmpty {
                            confirmingReply = true
                        }
                    }
                }
            }
        }
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.border, lineWidth: 1)
        )
    }

    private func questionCard(_ question: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("WAITING ON YOUR ANSWER")
                .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold))
                .tracking(Tokens.TypeScale.sectionLabel * Tokens.TypeScale.sectionLabelTrackingEm)
                .foregroundColor(Tokens.Colors.stateNeedsYou)
            Text(Format.clean(question))
                .font(.system(size: Tokens.TypeScale.body))
                .foregroundColor(Tokens.Colors.text)
                .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.warningBorder, lineWidth: 1)
        )
    }

    private var historyCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                SectionHeaderLabel("Session history")
                if let started = session.startedAt {
                    Text("Started \(Format.clock(epoch: started, timeZone: model.timeZone))")
                        .font(.system(size: Tokens.TypeScale.sectionLabel))
                        .foregroundColor(Tokens.Colors.textDim)
                }
            }

            if model.detailHistory.isEmpty {
                RoundedRectangle(cornerRadius: Tokens.Radii.bar)
                    .fill(session.state.color.opacity(0.85))
                    .frame(height: 8)
            } else {
                GeometryReader { geo in
                    let total = max(1, model.detailHistory.reduce(0) { acc, seg in
                        acc + max(1, (seg.to ?? model.now) - seg.from)
                    })
                    HStack(spacing: 2) {
                        ForEach(Array(model.detailHistory.enumerated()), id: \.offset) { _, seg in
                            let dur = max(1, (seg.to ?? model.now) - seg.from)
                            let fraction = CGFloat(dur) / CGFloat(total)
                            let segState = SessionState(rawValue: seg.state) ?? .idle
                            RoundedRectangle(cornerRadius: 2)
                                .fill(segState.color)
                                .frame(width: max(3, (geo.size.width - CGFloat(max(0, model.detailHistory.count - 1) * 2)) * fraction))
                        }
                    }
                }
                .frame(height: 8)
            }
        }
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.divider, lineWidth: 1)
        )
    }

    private func pingsCard(_ pings: SessionPings) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                SectionHeaderLabel("Last pings")
                WKActionButton("Ping now", systemImage: "bell", kind: .secondary, height: Tokens.Sizes.buttonHeightXs) {
                    Task { await model.notifyNow(sid: session.sid) }
                }
            }

            if let next = pings.next {
                HStack {
                    Text("Next ping (L\(next.level))")
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textSecondary)
                    Spacer()
                    Text(Format.clock(epoch: next.due, timeZone: model.timeZone))
                        .font(.system(size: Tokens.TypeScale.meta).monospacedDigit())
                        .foregroundColor(Tokens.Colors.accent)
                }
            }

            ForEach(pings.sent, id: \.at) { rec in
                HStack {
                    Text("Sent L\(rec.level)")
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textMuted)
                    Spacer()
                    Text(rec.channels.map(Format.channelWord).joined(separator: " + "))
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textDim)
                    Text(Format.clock(epoch: rec.at, timeZone: model.timeZone))
                        .font(.system(size: Tokens.TypeScale.meta).monospacedDigit())
                        .foregroundColor(Tokens.Colors.textMuted)
                }
            }

            if pings.sent.isEmpty && pings.next == nil {
                Text("No pings sent yet")
                    .font(.system(size: Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textDim)
            }
        }
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.divider, lineWidth: 1)
        )
    }

    private var transcriptCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionHeaderLabel("Recent transcript")
            ForEach(Array(model.detailTurns.enumerated()), id: \.offset) { _, turn in
                VStack(alignment: .leading, spacing: 3) {
                    Text(turn.role == "user" ? "You" : "Claude")
                        .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold))
                        .foregroundColor(turn.role == "user" ? Tokens.Colors.accent : Tokens.Colors.stateWorking)
                    Text(Format.clean(turn.text))
                        .font(.system(size: Tokens.TypeScale.bodySmall))
                        .foregroundColor(Tokens.Colors.textSecondary)
                        .lineLimit(4)
                        .textSelection(.enabled)
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Tokens.Colors.codeBlock)
                .cornerRadius(Tokens.Radii.strip)
            }
        }
        .padding(12)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.card)
                .stroke(Tokens.Colors.divider, lineWidth: 1)
        )
    }

    private var bottomActions: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                if session.capabilities.jump != nil && session.permission == nil {
                    WKActionButton("Jump to terminal", systemImage: "arrow.up.forward.app", kind: .accent, fullWidth: true) {
                        Task { await model.jump(sid: session.sid) }
                    }
                } else if session.permission == nil {
                    WKActionButton("Copy attach command", systemImage: "doc.on.doc", kind: .secondary, fullWidth: true) {
                        Task { await model.copyAttachCommand(session: session) }
                    }
                }
                WKActionButton(
                    session.muted ? "Unmute pings" : "Mute pings",
                    systemImage: session.muted ? "bell" : "bell.slash",
                    kind: .secondary,
                    fullWidth: true
                ) {
                    Task { await model.toggleMute(sid: session.sid, currentMuted: session.muted) }
                }
            }
            HStack(spacing: 8) {
                WKActionButton("Copy resume cmd", systemImage: "terminal", kind: .secondary, fullWidth: true) {
                    Task { await model.copyResumeCommand(session: session) }
                }
                WKActionButton("Open in Finder", systemImage: "folder", kind: .secondary, fullWidth: true) {
                    model.openFolderInFinder(session.cwd)
                }
            }
        }
    }
}
