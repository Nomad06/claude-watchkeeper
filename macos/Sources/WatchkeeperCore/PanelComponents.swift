import SwiftUI

private struct WatchkeeperSnapshotKey: EnvironmentKey {
    static let defaultValue = false
}

public extension EnvironmentValues {
    var watchkeeperIsSnapshot: Bool {
        get { self[WatchkeeperSnapshotKey.self] }
        set { self[WatchkeeperSnapshotKey.self] = newValue }
    }
}

public struct FocusRingModifier: ViewModifier {
    public let focused: Bool
    public let cornerRadius: CGFloat

    public init(focused: Bool, cornerRadius: CGFloat) {
        self.focused = focused
        self.cornerRadius = cornerRadius
    }

    public func body(content: Content) -> some View {
        content.overlay(
            RoundedRectangle(cornerRadius: cornerRadius)
                .stroke(Tokens.Colors.accent, lineWidth: focused ? 2 : 0)
        )
    }
}

public extension View {
    func watchkeeperFocusRing(_ focused: Bool, cornerRadius: CGFloat = Tokens.Radii.button) -> some View {
        modifier(FocusRingModifier(focused: focused, cornerRadius: cornerRadius))
    }
}

public enum WatchkeeperButtonKind {
    case accent
    case secondary
    case danger
    case ghost
}

public struct WKActionButton: View {
    public let title: String
    public let systemImage: String?
    public let kind: WatchkeeperButtonKind
    public let height: CGFloat
    public let fullWidth: Bool
    public let action: () -> Void

    @State private var isHovered = false
    @FocusState private var isFocused: Bool

    public init(
        _ title: String,
        systemImage: String? = nil,
        kind: WatchkeeperButtonKind = .secondary,
        height: CGFloat = Tokens.Sizes.buttonHeightSm,
        fullWidth: Bool = false,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.systemImage = systemImage
        self.kind = kind
        self.height = height
        self.fullWidth = fullWidth
        self.action = action
    }

    public var body: some View {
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
            .frame(maxWidth: fullWidth ? .infinity : nil)
            .frame(height: height)
            .background(backgroundColor)
            .cornerRadius(Tokens.Radii.button)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radii.button)
                    .stroke(borderColor, lineWidth: 1)
            )
        }
        .buttonStyle(PressedScaleStyle())
        .focusable()
        .focused($isFocused)
        .watchkeeperFocusRing(isFocused, cornerRadius: Tokens.Radii.button)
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
}

private struct PressedScaleStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(
                configuration.isPressed
                    ? Tokens.Colors.control.opacity(0.35)
                    : Color.clear
            )
            .cornerRadius(Tokens.Radii.button)
    }
}

public struct StateChip: View {
    public let state: SessionState

    public init(state: SessionState) {
        self.state = state
    }

    public var body: some View {
        Text(state.chipLabel)
            .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold))
            .foregroundColor(textColor)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(bgColor)
            .cornerRadius(Tokens.Radii.chip)
    }

    private var textColor: Color {
        switch state {
        case .needsYou: Tokens.Colors.stateNeedsYou
        case .blocked: Tokens.Colors.stateBlocked
        case .done: Tokens.Colors.stateDone
        case .working: Tokens.Colors.stateWorking
        case .idle: Tokens.Colors.stateIdle
        }
    }

    private var bgColor: Color {
        switch state {
        case .needsYou: Tokens.Colors.chipNeedsYou
        case .blocked: Tokens.Colors.dangerSurface
        case .done: Tokens.Colors.chipDone
        case .working: Tokens.Colors.surface
        case .idle: Tokens.Colors.surface
        }
    }
}

public struct SectionHeaderLabel: View {
    public let title: String
    public let count: Int?

    public init(_ title: String, count: Int? = nil) {
        self.title = title
        self.count = count
    }

    public var body: some View {
        HStack(spacing: 6) {
            Text(title.uppercased())
                .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold))
                .tracking(Tokens.TypeScale.sectionLabel * Tokens.TypeScale.sectionLabelTrackingEm)
                .foregroundColor(Tokens.Colors.textMuted)
            if let count {
                Text("\(count)")
                    .font(.system(size: Tokens.TypeScale.sectionLabel, weight: .semibold).monospacedDigit())
                    .foregroundColor(Tokens.Colors.textDim)
            }
            Spacer()
        }
        .padding(.horizontal, 2)
    }
}
