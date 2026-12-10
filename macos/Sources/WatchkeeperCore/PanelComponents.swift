import SwiftUI

private struct WatchkeeperSnapshotKey: EnvironmentKey {
    static let defaultValue = false
}

public extension EnvironmentValues {
    /// True while a snapshot test renders a view: no animation, no scrolling.
    var watchkeeperIsSnapshot: Bool {
        get { self[WatchkeeperSnapshotKey.self] }
        set { self[WatchkeeperSnapshotKey.self] = newValue }
    }
}

/// The type of the panel: system font for the design's Inter, system monospace for its
/// JetBrains Mono (`tokens.native.font`).
public enum WKFont {
    public static func ui(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight)
    }

    public static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }
}

/// An uppercase label: group headers (`section_label`) and card labels (`card_label`).
public struct CapsLabel: View {
    let text: String
    let size: CGFloat
    let trackingEm: CGFloat
    let color: Color

    public init(_ text: String, size: CGFloat, trackingEm: CGFloat, color: Color) {
        self.text = text
        self.size = size
        self.trackingEm = trackingEm
        self.color = color
    }

    public static func section(_ text: String, color: Color) -> CapsLabel {
        CapsLabel(text, size: Tokens.TypeScale.sectionLabel, trackingEm: Tokens.TypeScale.sectionLabelTrackingEm, color: color)
    }

    public static func card(_ text: String) -> CapsLabel {
        CapsLabel(text, size: Tokens.TypeScale.cardLabel, trackingEm: Tokens.TypeScale.cardLabelTrackingEm, color: Tokens.Colors.textDim)
    }

    public var body: some View {
        Text(text.uppercased())
            .font(WKFont.ui(size, .semibold))
            .tracking(size * trackingEm)
            .foregroundColor(color)
            .lineLimit(1)
    }
}

/// "folder · mission" on one line: the folder in semibold, the mission muted.
public struct FolderMissionText: View {
    let folder: String
    let mission: String
    let size: CGFloat

    public init(folder: String, mission: String, size: CGFloat) {
        self.folder = folder
        self.mission = mission
        self.size = size
    }

    public var body: some View {
        let head = Text(folder).font(WKFont.ui(size, .semibold)).foregroundColor(Tokens.Colors.text)
        let line = mission.isEmpty
            ? head
            : head + Text(" · \(mission)").font(WKFont.ui(size)).foregroundColor(Tokens.Colors.textMuted)
        return line.lineLimit(1).truncationMode(.tail)
    }
}

public enum WKButtonKind: Sendable {
    /// Amber fill (`accent`, `on_accent` text).
    case accent
    /// `control` fill.
    case secondary
    /// Needs-fixing card secondary (`danger_control`).
    case danger
    /// 1 pt `control` outline, no fill (`m2` footer "Pause 1 hour").
    case outline
    /// Amber text, no fill ("Open in Terminal", "Jump to the terminal instead").
    case link
}

/// The plan's states (Part A item 6): hover = `row_selected`, pressed = `control`,
/// focus = 2 pt `accent` ring.
public struct WKButtonStyle: ButtonStyle {
    let kind: WKButtonKind
    let height: CGFloat?
    let fontSize: CGFloat
    let weight: Font.Weight
    let horizontalPadding: CGFloat
    let fill: Bool
    let radius: CGFloat

    public init(
        _ kind: WKButtonKind,
        height: CGFloat? = Tokens.Sizes.buttonHeightSmall,
        fontSize: CGFloat = Tokens.TypeScale.bodySmall,
        weight: Font.Weight? = nil,
        horizontalPadding: CGFloat = 11,
        fill: Bool = false,
        radius: CGFloat = Tokens.Radii.button
    ) {
        self.kind = kind
        self.height = height
        self.fontSize = fontSize
        self.weight = weight ?? (kind == .accent ? .semibold : .medium)
        self.horizontalPadding = horizontalPadding
        self.fill = fill
        self.radius = radius
    }

    public func makeBody(configuration: Configuration) -> some View {
        WKButtonBody(style: self, configuration: configuration)
    }

    struct WKButtonBody: View {
        let style: WKButtonStyle
        let configuration: Configuration
        @State private var hovering = false
        @Environment(\.isFocused) private var focused
        @Environment(\.isEnabled) private var enabled

        var body: some View {
            configuration.label
                .font(WKFont.ui(style.fontSize, style.weight))
                .foregroundColor(foreground)
                .lineLimit(1)
                .padding(.horizontal, style.kind == .link ? 0 : style.horizontalPadding)
                .frame(maxWidth: style.fill ? .infinity : nil)
                .frame(height: style.height)
                .background(RoundedRectangle(cornerRadius: style.radius).fill(background))
                .overlay(
                    RoundedRectangle(cornerRadius: style.radius)
                        .strokeBorder(Tokens.Colors.border, lineWidth: style.kind == .outline ? 1 : 0)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: style.radius)
                        .stroke(Tokens.Colors.accent, lineWidth: focused ? 2 : 0)
                )
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
                .reportsFocus()
        }

        private var foreground: Color {
            if !enabled { return Tokens.Colors.disabledIcon }
            switch style.kind {
            case .accent: return Tokens.Colors.onAccent
            case .secondary, .outline: return Tokens.Colors.text
            case .danger: return Tokens.Colors.dangerControlText
            case .link: return Tokens.Colors.accent
            }
        }

        private var background: Color {
            switch style.kind {
            case .accent: return Tokens.Colors.accent
            case .secondary: return Tokens.Colors.control
            case .danger: return Tokens.Colors.dangerControl
            case .outline, .link:
                if configuration.isPressed { return Tokens.Colors.control }
                return hovering && style.kind == .outline ? Tokens.Colors.rowSelected : .clear
            }
        }
    }
}

/// Hover tint for list rows (`row_selected`), and the selected row's fill.
public struct RowBackground: View {
    let selected: Bool
    @State private var hovering = false

    public init(selected: Bool) {
        self.selected = selected
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: Tokens.Radii.row)
            .fill(selected || hovering ? Tokens.Colors.rowSelected : Color.clear)
            .onHover { hovering = $0 }
    }
}

/// A round badge with one glyph: the red `!` of needs fixing, the grey `i` of a notice.
public struct BadgeGlyph: View {
    let glyph: String
    let color: Color

    public init(_ glyph: String, color: Color) {
        self.glyph = glyph
        self.color = color
    }

    public var body: some View {
        Text(glyph)
            .font(WKFont.ui(Tokens.TypeScale.meta, .bold))
            .foregroundColor(Color(nsColor: Tokens.Colors.menuBadgeTextNS))
            .frame(width: 18, height: 18)
            .background(Circle().fill(color))
            .accessibilityHidden(true)
    }
}

/// Lays out children in equal columns, like the design's CSS grids.
public struct ColumnGrid<Item: Hashable, Cell: View>: View {
    let items: [Item]
    let columns: Int
    let spacing: CGFloat
    let cell: (Item) -> Cell

    public init(_ items: [Item], columns: Int, spacing: CGFloat, @ViewBuilder cell: @escaping (Item) -> Cell) {
        self.items = items
        self.columns = columns
        self.spacing = spacing
        self.cell = cell
    }

    public var body: some View {
        let rows = stride(from: 0, to: items.count, by: columns).map { Array(items[$0..<min($0 + columns, items.count)]) }
        VStack(spacing: spacing) {
            ForEach(rows.indices, id: \.self) { r in
                HStack(spacing: spacing) {
                    ForEach(rows[r], id: \.self) { item in
                        cell(item).frame(maxWidth: .infinity)
                    }
                    if rows[r].count < columns {
                        ForEach(0..<(columns - rows[r].count), id: \.self) { _ in
                            Color.clear.frame(maxWidth: .infinity, maxHeight: 1)
                        }
                    }
                }
            }
        }
    }
}

public struct Divider1: View {
    public init() {}

    public var body: some View {
        Rectangle().fill(Tokens.Colors.divider).frame(height: 1)
    }
}

/// Tells `ControlFocus.shared` while the enclosing button has keyboard focus, so the panel
/// leaves Space and Return to it.
struct ReportsFocus: ViewModifier {
    @Environment(\.isFocused) private var focused
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .onChange(of: focused) { ControlFocus.shared.set(id, focused: $0) }
            .onDisappear { ControlFocus.shared.set(id, focused: false) }
    }
}

extension View {
    func reportsFocus() -> some View {
        modifier(ReportsFocus())
    }
}
