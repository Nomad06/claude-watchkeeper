import SwiftUI

/// The logbook (`m4`): one day's entries, 14 days of bars, the selected entry expanded in place.
struct LogbookView: View {
    @ObservedObject var model: AppModel
    let maxListHeight: CGFloat
    let scrollable: Bool
    @FocusState private var searchFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            PanelHeader(model: model, compact: true)
            if model.searchOpen {
                searchField
            } else {
                dayNav
                bars
            }
            ScrollList(maxHeight: maxListHeight, scrollable: scrollable, scrollTo: model.selectedLogbookID) {
                entries
            }
            footer
        }
    }

    // MARK: Day and bars

    private var dayNav: some View {
        let isToday = model.logbookDate >= model.todayString
        return HStack(spacing: 6) {
            Button {
                Task { await model.shiftLogbookDay(-1) }
            } label: {
                navIcon(left: true, enabled: true).reportsFocus()
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Copy.previousDay)
            Text(Format.dayTitle(dateString: model.logbookDate, todayString: model.todayString, timeZone: model.timeZone))
                .font(WKFont.ui(Tokens.TypeScale.rowTitle, .semibold))
                .foregroundColor(Tokens.Colors.text)
                .frame(maxWidth: .infinity)
                .accessibilityAddTraits(.isHeader)
            Button {
                Task { await model.shiftLogbookDay(1) }
            } label: {
                navIcon(left: false, enabled: !isToday).reportsFocus()
            }
            .buttonStyle(.plain)
            .disabled(isToday)
            .accessibilityLabel(Copy.nextDay)
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
    }

    private func navIcon(left: Bool, enabled: Bool) -> some View {
        StrokeIcon(
            IconPaths.chevron(left: left), box: 24, size: 14, lineWidth: 2.2,
            color: enabled ? Tokens.Colors.text : Tokens.Colors.disabledIcon
        )
        .frame(width: Tokens.Sizes.buttonHeightSmall, height: Tokens.Sizes.buttonHeightSmall)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.button).fill(enabled ? Tokens.Colors.rowSelected : Tokens.Colors.surface))
    }

    private var bars: some View {
        let today = model.todayString
        let list = Presentation.bars(
            days: model.logbookDays14, today: today, selected: model.logbookDate, timeZone: model.timeZone,
            maxHeight: 30, emptyHeight: 2, minHeight: 3
        )
        let todayCount = model.logbookDays14.first { $0.date == today }?.entries ?? model.todayClosedCount
        return VStack(spacing: 4) {
            HStack(alignment: .bottom, spacing: 4) {
                ForEach(list) { b in
                    RoundedRectangle(cornerRadius: b.count == 0 ? 1 : 2)
                        .fill(b.selected ? Tokens.Colors.accent : (b.count == 0 ? Tokens.Colors.control : Tokens.Colors.chartBar))
                        .frame(maxWidth: .infinity)
                        .frame(height: b.height)
                        .contentShape(Rectangle())
                        .onTapGesture {
                            model.selectedLogbookID = nil
                            Task { await model.loadLogbook(date: b.date) }
                        }
                        .accessibilityElement()
                        .accessibilityLabel(Presentation.barLabel(b, today: today, timeZone: model.timeZone))
                        .accessibilityAddTraits(b.selected ? [.isButton, .isSelected] : .isButton)
                        .accessibilityAction {
                            model.selectedLogbookID = nil
                            Task { await model.loadLogbook(date: b.date) }
                        }
                }
            }
            .frame(height: 34, alignment: .bottom)
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Copy.sessionsPerDay)
            HStack {
                Text(list.first.map { Format.shortDay(dateString: $0.date, timeZone: model.timeZone) } ?? "")
                Spacer(minLength: 0)
                Text(Copy.sessionsToday(todayCount))
            }
            .font(WKFont.ui(Tokens.TypeScale.sectionLabel))
            .foregroundColor(Tokens.Colors.textDim)
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 10)
    }

    private var searchField: some View {
        TextField(Copy.searchPlaceholder, text: $model.searchQuery)
            .textFieldStyle(.plain)
            .font(WKFont.ui(Tokens.TypeScale.bodySmall))
            .foregroundColor(Tokens.Colors.text)
            .focused($searchFocused)
            .onSubmit { Task { await model.performLogbookSearch() } }
            .padding(.horizontal, 10)
            .frame(height: Tokens.Sizes.buttonHeightSm)
            .background(RoundedRectangle(cornerRadius: Tokens.Radii.button).fill(Tokens.Colors.input))
            .overlay(RoundedRectangle(cornerRadius: Tokens.Radii.button).strokeBorder(Tokens.Colors.accent, lineWidth: searchFocused ? 2 : 1))
            .padding(.horizontal, Tokens.Sizes.popoverPadding)
            .onAppear { searchFocused = true }
    }

    // MARK: Entries

    @ViewBuilder
    private var entries: some View {
        let list = model.logbookList
        VStack(alignment: .leading, spacing: 0) {
            if list.isEmpty {
                Text(model.searchOpen && !model.searchQuery.isEmpty ? Copy.noResults : Copy.noEntries)
                    .font(WKFont.ui(Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textDim)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Tokens.Sizes.popoverPadding)
                    .padding(.vertical, 12)
            }
            ForEach(Array(list.enumerated()), id: \.element.id) { i, e in
                Group {
                    if e.id == model.selectedLogbookID {
                        selectedCard(e)
                    } else {
                        row(e)
                    }
                }
                .padding(.top, i == 0 ? 12 : (list[i - 1].id == model.selectedLogbookID ? 4 : 0))
                .id(e.id)
            }
        }
        .padding(.horizontal, 8)
    }

    private func row(_ e: LogbookEntry) -> some View {
        HStack(spacing: 8) {
            Text(Presentation.timeSpan(e, timeZone: model.timeZone))
                .font(WKFont.mono(Tokens.TypeScale.cardLabel))
                .foregroundColor(Tokens.Colors.textDim)
                .lineLimit(1)
                .fixedSize()
                .frame(minWidth: 92, alignment: .leading)
            FolderMissionText(folder: Format.clean(e.folder), mission: Format.clean(e.mission ?? ""), size: Tokens.TypeScale.body)
                .frame(maxWidth: .infinity, alignment: .leading)
            marker(e)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(RowBackground(selected: false))
        .contentShape(Rectangle())
        .onTapGesture { Task { await model.selectLogbookEntry(e) } }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }

    @ViewBuilder
    private func marker(_ e: LogbookEntry) -> some View {
        if Presentation.entryIsDone(e) {
            StrokeIcon(IconPaths.check, box: 12, size: 12, lineWidth: 2, color: Tokens.Colors.stateDone)
                .accessibilityHidden(false)
                .accessibilityLabel(Copy.entryDone)
        } else {
            HStack(spacing: 5) {
                if let st = Presentation.entryState(e) {
                    StateGlyphView(state: st, size: 11, animate: false)
                }
                Text(Copy.stillOpen)
            }
            .font(WKFont.ui(Tokens.TypeScale.cardLabel))
            .foregroundColor(Tokens.Colors.stateStale)
        }
    }

    private func selectedCard(_ e: LogbookEntry) -> some View {
        let card = Presentation.logbookCard(e)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(Presentation.timeSpan(e, timeZone: model.timeZone))
                        .font(WKFont.mono(Tokens.TypeScale.cardLabel))
                        .foregroundColor(Tokens.Colors.textDim)
                    FolderMissionText(folder: Format.clean(e.folder), mission: Format.clean(e.mission ?? ""), size: Tokens.TypeScale.rowTitle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if Presentation.entryIsDone(e) {
                    HStack(spacing: 5) {
                        StrokeIcon(IconPaths.check, box: 12, size: 10, lineWidth: 2, color: Tokens.Colors.stateDone)
                        Text(Copy.entryDone)
                    }
                    .font(WKFont.ui(Tokens.TypeScale.cardLabel, .semibold))
                    .foregroundColor(Tokens.Colors.stateDone)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(Tokens.Colors.chipDone))
                } else {
                    marker(e)
                }
            }
            if !card.fields.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(card.fields.indices, id: \.self) { i in
                        let f = card.fields[i]
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(f.label)
                                .foregroundColor(Tokens.Colors.textDim)
                                .frame(width: 62, alignment: .leading)
                            Text(f.value)
                                .foregroundColor(f.dim ? Tokens.Colors.textMuted : Tokens.Colors.text)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                }
                .font(WKFont.ui(Tokens.TypeScale.bodySmall))
            }
            if let by = card.writtenBy {
                Text(by)
                    .font(WKFont.ui(Tokens.TypeScale.sectionLabel))
                    .foregroundColor(Tokens.Colors.textDim)
            }
            HStack(spacing: 6) {
                if model.canResumeInNewTab {
                    Button(Copy.resumeInNewTab) { Task { await model.resumeInNewTab(e) } }
                        .buttonStyle(WKButtonStyle(.accent))
                }
                Button(Copy.copyResumeCommand) { model.copyLogbookResume(e) }
                    .buttonStyle(WKButtonStyle(.secondary))
            }
        }
        .padding(.horizontal, 10)
        .padding(.top, 10)
        .padding(.bottom, 12)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.card).fill(Tokens.Colors.rowSelected))
    }

    // MARK: Footer

    private var footer: some View {
        let entryDay = model.selectedLogbookEntry?.day(timeZone: model.timeZone) ?? model.logbookDate
        return VStack(alignment: .leading, spacing: 6) {
            HStack {
                Button(entryDay == model.todayString ? Copy.openTodaysFile : Copy.openThisDaysFile) {
                    Task { await model.openLogbookFile() }
                }
                .buttonStyle(WKButtonStyle(.link, height: nil))
                Spacer(minLength: 0)
                Button { model.toggleSearch() } label: {
                    Text(Copy.searchDays(Tokens.Shortcuts.searchLogbook)).reportsFocus()
                }
                    .buttonStyle(.plain)
                    .font(WKFont.ui(Tokens.TypeScale.bodySmall))
                    .foregroundColor(Tokens.Colors.textDim)
            }
            Text(Copy.logbookRule(model.logbookAfterMinutes))
                .font(WKFont.ui(Tokens.TypeScale.cardLabel))
                .foregroundColor(Tokens.Colors.textDim)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, Tokens.Sizes.popoverPadding)
        .padding(.top, 10)
        .padding(.bottom, 12)
        .overlay(alignment: .top) { Divider1() }
        .padding(.top, 10)
    }
}
