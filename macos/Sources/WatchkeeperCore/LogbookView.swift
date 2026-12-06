import SwiftUI

public struct LogbookView: View {
    @ObservedObject public var model: AppModel

    public init(model: AppModel) {
        self.model = model
    }

    private var displayedEntries: [LogbookEntry] {
        if model.searchOpen && !model.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return model.searchResults
        }
        return model.logbookEntries
    }

    private var selectedEntry: LogbookEntry? {
        if let sel = model.selectedLogbookSID,
           let match = displayedEntries.first(where: { $0.sid == sel }) {
            return match
        }
        return displayedEntries.first
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            dayBar
            if model.searchOpen {
                searchField
            }
            chart14Days
            if displayedEntries.isEmpty {
                emptyLogbook
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(displayedEntries) { entry in
                        LogbookEntryRow(
                            entry: entry,
                            timeZone: model.timeZone,
                            isSelected: entry.sid == selectedEntry?.sid,
                            onSelect: { Task { await model.selectLogbookEntry(sid: entry.sid) } }
                        )
                    }
                }
                if let entry = selectedEntry {
                    LogbookDetailCard(
                        entry: entry,
                        canResumeInNewTab: model.canResumeInNewTab,
                        onResumeInNewTab: { Task { await model.resumeInNewTab(sid: entry.sid) } },
                        onCopyResume: { model.copyText(entry.resumeCmd, feedback: "Copied resume command") },
                        onOpenFinder: {
                            if let cwd = entry.cwd { model.openFolderInFinder(cwd) }
                        },
                        onOpenFile: { Task { await model.openTodayLogbookFile() } }
                    )
                }
            }
        }
    }

    private var dayBar: some View {
        HStack(spacing: 8) {
            Button {
                let prev = Format.shiftDay(dateString: model.logbookDate, byDays: -1, timeZone: model.timeZone)
                Task { await model.loadLogbook(date: prev) }
            } label: {
                Image(systemName: "chevron.left")
                    .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                    .foregroundColor(Tokens.Colors.textMuted)
                    .frame(width: 24, height: 24)
                    .background(Tokens.Colors.surface)
                    .cornerRadius(Tokens.Radii.button)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Previous day")

            Text(Format.dayTitle(dateString: model.logbookDate, todayString: model.todayString, timeZone: model.timeZone))
                .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            Button {
                let next = Format.shiftDay(dateString: model.logbookDate, byDays: 1, timeZone: model.timeZone)
                if next <= model.todayString {
                    Task { await model.loadLogbook(date: next) }
                }
            } label: {
                Image(systemName: "chevron.right")
                    .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                    .foregroundColor(model.logbookDate >= model.todayString ? Tokens.Colors.disabledIcon : Tokens.Colors.textMuted)
                    .frame(width: 24, height: 24)
                    .background(Tokens.Colors.surface)
                    .cornerRadius(Tokens.Radii.button)
            }
            .buttonStyle(.plain)
            .disabled(model.logbookDate >= model.todayString)
            .accessibilityLabel("Next day")

            Spacer()

            Button {
                model.searchOpen.toggle()
                if !model.searchOpen {
                    model.searchQuery = ""
                    model.searchResults = []
                }
            } label: {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: Tokens.TypeScale.meta, weight: .semibold))
                    .foregroundColor(model.searchOpen ? Tokens.Colors.onAccent : Tokens.Colors.textMuted)
                    .frame(width: 26, height: 24)
                    .background(model.searchOpen ? Tokens.Colors.accent : Tokens.Colors.surface)
                    .cornerRadius(Tokens.Radii.button)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Search logbook")
        }
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .foregroundColor(Tokens.Colors.textDim)
                .font(.system(size: Tokens.TypeScale.meta))
            TextField("Search past sessions…", text: $model.searchQuery)
                .textFieldStyle(.plain)
                .font(.system(size: Tokens.TypeScale.body))
                .foregroundColor(Tokens.Colors.text)
                .onSubmit {
                    Task { await model.performLogbookSearch() }
                }
                .onChange(of: model.searchQuery) { _ in
                    Task { await model.performLogbookSearch() }
                }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(Tokens.Colors.input)
        .cornerRadius(Tokens.Radii.button)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radii.button)
                .stroke(Tokens.Colors.border, lineWidth: 1)
        )
    }

    private var chart14Days: some View {
        let maxCount = max(1, model.logbookDays14.map(\.entries).max() ?? 1)
        return VStack(alignment: .leading, spacing: 6) {
            SectionHeaderLabel("Last 14 days")
            HStack(alignment: .bottom, spacing: 4) {
                ForEach(model.logbookDays14) { day in
                    let isSelected = day.date == model.logbookDate
                    let ratio = day.entries > 0 ? CGFloat(day.entries) / CGFloat(maxCount) : 0
                    let barHeight: CGFloat = day.entries == 0 ? 4 : max(7, ratio * 34)
                    Button {
                        Task { await model.loadLogbook(date: day.date) }
                    } label: {
                        VStack(spacing: 3) {
                            Spacer(minLength: 0)
                            RoundedRectangle(cornerRadius: Tokens.Radii.bar)
                                .fill(
                                    isSelected
                                        ? Tokens.Colors.accent
                                        : (day.entries == 0 ? Tokens.Colors.barEmpty : Tokens.Colors.chartBar)
                                )
                                .frame(height: barHeight)
                        }
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(Format.shortDay(dateString: day.date, timeZone: model.timeZone)): \(day.entries) sessions")
                }
            }
            .padding(10)
            .background(Tokens.Colors.surface)
            .cornerRadius(Tokens.Radii.card)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.card)
                    .stroke(Tokens.Colors.divider, lineWidth: 1)
            )
        }
    }

    private var emptyLogbook: some View {
        VStack(spacing: 6) {
            Text(model.searchOpen ? "No matching sessions" : "No sessions closed on this day")
                .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)
            Text("Closed sessions are archived after \(model.logbookAfterMinutes) minutes.")
                .font(.system(size: Tokens.TypeScale.bodySmall))
                .foregroundColor(Tokens.Colors.textMuted)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 22)
        .background(Tokens.Colors.surface)
        .cornerRadius(Tokens.Radii.card)
    }
}

private struct LogbookEntryRow: View {
    let entry: LogbookEntry
    let timeZone: TimeZone
    let isSelected: Bool
    let onSelect: () -> Void

    private var timeSpan: String {
        switch (entry.startedAt, entry.endedAt) {
        case (let s?, let e?): "\(Format.clock(epoch: s, timeZone: timeZone))–\(Format.clock(epoch: e, timeZone: timeZone))"
        case (_, let e?): Format.clock(epoch: e, timeZone: timeZone)
        default: ""
        }
    }

    var body: some View {
        Button(action: onSelect) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text(Format.clean(entry.folder))
                            .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                            .foregroundColor(Tokens.Colors.text)
                            .lineLimit(1)
                        Spacer()
                        if !timeSpan.isEmpty {
                            Text(timeSpan)
                                .font(.system(size: Tokens.TypeScale.meta).monospacedDigit())
                                .foregroundColor(Tokens.Colors.textDim)
                        }
                    }
                    if let mission = entry.mission, !mission.isEmpty {
                        Text(Format.clean(mission))
                            .font(.system(size: Tokens.TypeScale.bodySmall))
                            .foregroundColor(Tokens.Colors.textMuted)
                            .lineLimit(1)
                    }
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .background(isSelected ? Tokens.Colors.rowSelected : Tokens.Colors.surface.opacity(0.65))
            .cornerRadius(Tokens.Radii.row)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.row)
                    .stroke(isSelected ? Tokens.Colors.accent.opacity(0.7) : Color.clear, lineWidth: 1.5)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

private struct LogbookDetailCard: View {
    let entry: LogbookEntry
    let canResumeInNewTab: Bool
    let onResumeInNewTab: () -> Void
    let onCopyResume: () -> Void
    let onOpenFinder: () -> Void
    let onOpenFile: () -> Void

    private var goalText: String? {
        let t = entry.summary?.goal ?? entry.mission
        return t.flatMap { $0.isEmpty ? nil : Format.clean($0) }
    }

    private var nextText: String? {
        let t = entry.summary?.next ?? entry.next
        return t.flatMap { $0.isEmpty ? nil : Format.clean($0) }
    }

    // M4 rule: before M10, logbook_summary=basic hides Done, Blocked, and "Summary written by".
    private var showExtendedSummary: Bool {
        guard let model = entry.summaryModel, !model.isEmpty else { return false }
        return model != "basic"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(Format.clean(entry.folder))
                .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            if let goalText {
                cardField(label: "GOAL", value: goalText)
            }
            if showExtendedSummary, let done = entry.summary?.done, !done.isEmpty {
                cardField(label: "DONE", value: Format.clean(done))
            }
            if let nextText {
                cardField(label: "NEXT", value: nextText)
            }
            if showExtendedSummary, let blocked = entry.summary?.blocked, !blocked.isEmpty {
                cardField(label: "BLOCKED", value: Format.clean(blocked))
            }
            if showExtendedSummary, let summaryModel = entry.summaryModel {
                Text("Summary written by \(summaryModel)")
                    .font(.system(size: Tokens.TypeScale.sectionLabel))
                    .foregroundColor(Tokens.Colors.textDim)
            }

            HStack(spacing: 8) {
                if canResumeInNewTab {
                    WKActionButton("Resume in new tab", systemImage: "plus.square.on.square", kind: .accent, fullWidth: true, action: onResumeInNewTab)
                }
                WKActionButton("Copy resume cmd", systemImage: "doc.on.doc", kind: .secondary, fullWidth: !canResumeInNewTab, action: onCopyResume)
            }
            HStack(spacing: 8) {
                if entry.cwd != nil {
                    WKActionButton("Open in Finder", systemImage: "folder", kind: .secondary, fullWidth: true, action: onOpenFinder)
                }
                WKActionButton("Open day's log", systemImage: "doc.text", kind: .secondary, fullWidth: true, action: onOpenFile)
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

    private func cardField(label: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.system(size: Tokens.TypeScale.cardLabel, weight: .semibold))
                .tracking(Tokens.TypeScale.cardLabel * Tokens.TypeScale.cardLabelTrackingEm)
                .foregroundColor(Tokens.Colors.textMuted)
            Text(value)
                .font(.system(size: Tokens.TypeScale.bodySmall))
                .foregroundColor(Tokens.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
