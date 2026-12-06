import AppKit
import SwiftUI

public enum MenuBarAppearance: Sendable, Equatable {
    case light
    case dark

    public static func current(for appearance: NSAppearance?) -> MenuBarAppearance {
        guard let appearance else { return .dark }
        let match = appearance.bestMatch(from: [.darkAqua, .aqua])
        return match == .aqua ? .light : .dark
    }

    @MainActor
    public static func currentFromApp() -> MenuBarAppearance {
        current(for: NSApp?.effectiveAppearance)
    }
}

/// Resolved presentation for the NSStatusItem following `m1-icon.html` precedence:
/// 1. needsFixing (`!` red badge) when agent unreachable or snapshot has problems
/// 2. paused (bell-slash + optional waiting pill)
/// 3. quiet (moon + optional waiting pill)
/// 4. waiting (amber pill + optional orange longest wait when any waiting session is stale)
/// 5. done (green check + count when waiting == 0 && done > 0)
/// 6. open (plain open-session count when idle/working exist and no waiting/done)
/// 7. clear (anchor only)
public enum StatusItemPresentation: Sendable, Equatable {
    case needsFixing(count: Int?)
    case paused(waitingCount: Int)
    case quiet(waitingCount: Int)
    case waiting(count: Int, longestStaleWait: String?)
    case done(count: Int)
    case open(count: Int)
    case clear

    public static func resolve(
        snapshot: Snapshot,
        now: Int64,
        agentReachable: Bool
    ) -> StatusItemPresentation {
        let waitingSessions = snapshot.sessions.filter { $0.group == 1 }
        let waitingCount = waitingSessions.count
        let doneCount = snapshot.sessions.filter { $0.group == 2 }.count
        let openCount = snapshot.sessions.count

        if !agentReachable || !snapshot.problems.isEmpty {
            return .needsFixing(count: waitingCount > 0 ? waitingCount : nil)
        }
        if let pausedUntil = snapshot.signals.pausedUntil, pausedUntil > now {
            return .paused(waitingCount: waitingCount)
        }
        if let quietUntil = snapshot.signals.quietUntil, quietUntil > now {
            return .quiet(waitingCount: waitingCount)
        }
        if waitingCount > 0 {
            let staleSince = waitingSessions
                .filter(\.stale)
                .compactMap(\.since)
                .min()
            let waitText = staleSince.map { Format.age(seconds: now - $0) }
            return .waiting(count: waitingCount, longestStaleWait: waitText)
        }
        if doneCount > 0 {
            return .done(count: doneCount)
        }
        if openCount > 0 {
            return .open(count: openCount)
        }
        return .clear
    }

    public var accessibilityLabel: String {
        switch self {
        case .needsFixing:
            return "Watchkeeper — needs attention"
        case .paused(let count):
            return count > 0
                ? "Watchkeeper — paused, \(count) waiting"
                : "Watchkeeper — notifications paused"
        case .quiet(let count):
            return count > 0
                ? "Watchkeeper — quiet hours, \(count) waiting"
                : "Watchkeeper — quiet hours active"
        case .waiting(let count, let wait):
            if let wait {
                return "Watchkeeper — \(count) waiting, longest \(wait)"
            }
            return "Watchkeeper — \(count) waiting"
        case .done(let count):
            return "Watchkeeper — \(count) done"
        case .open(let count):
            return "Watchkeeper — \(count) open"
        case .clear:
            return "Watchkeeper"
        }
    }
}

public enum StatusItemRenderer {
    public static func render(
        presentation: StatusItemPresentation,
        appearance: MenuBarAppearance
    ) -> NSImage {
        let iconHeight: CGFloat = 20
        let iconSize = Tokens.Sizes.menuBarIcon // 16
        let fgColor: NSColor = appearance == .dark
            ? NSColor(white: 1.0, alpha: 0.92)
            : NSColor(white: 0.0, alpha: 0.85)
        let mutedFgColor: NSColor = appearance == .dark
            ? NSColor(white: 1.0, alpha: 0.55)
            : NSColor(white: 0.0, alpha: 0.50)

        let pillFont = NSFont.monospacedDigitSystemFont(ofSize: Tokens.TypeScale.menuPillFont, weight: .semibold)
        let textFont = NSFont.monospacedDigitSystemFont(ofSize: Tokens.TypeScale.meta, weight: .medium)

        var componentsWidth: CGFloat = iconSize // anchor
        let gap: CGFloat = 5

        let pillTitle: String? = switch presentation {
        case .waiting(let count, _): "\(count)"
        case .paused(let count) where count > 0: "\(count)"
        case .quiet(let count) where count > 0: "\(count)"
        default: nil
        }

        let pillWidth: CGFloat = pillTitle.map { title in
            let measured = (title as NSString).size(withAttributes: [.font: pillFont]).width + 10
            return max(Tokens.Sizes.menuPillMinWidth, ceil(measured))
        } ?? 0

        if pillWidth > 0 {
            componentsWidth += gap + pillWidth
        }

        let waitText: String? = if case .waiting(_, let w) = presentation { w } else { nil }
        let waitWidth: CGFloat = waitText.map {
            ceil(($0 as NSString).size(withAttributes: [.font: textFont]).width)
        } ?? 0
        if waitWidth > 0 {
            componentsWidth += 4 + waitWidth
        }

        switch presentation {
        case .needsFixing:
            componentsWidth += 4 + 14 // red "!" badge
        case .paused, .quiet:
            componentsWidth += 4 + 12 // bell-slash or moon
        case .done(let count):
            let w = ceil(("\(count)" as NSString).size(withAttributes: [.font: pillFont]).width)
            componentsWidth += gap + 11 + 3 + w
        case .open(let count):
            let w = ceil(("\(count)" as NSString).size(withAttributes: [.font: textFont]).width)
            componentsWidth += 4 + w
        case .waiting, .clear:
            break
        }

        let totalWidth = ceil(componentsWidth + 8)
        let size = NSSize(width: totalWidth, height: iconHeight)

        let image = NSImage(size: size, flipped: false) { bounds in
            var x: CGFloat = 4
            let anchorColor: NSColor = switch presentation {
            case .paused, .quiet: mutedFgColor
            default: fgColor
            }
            let anchorRect = CGRect(
                x: x,
                y: (bounds.height - iconSize) / 2,
                width: iconSize,
                height: iconSize
            )
            WatchkeeperIcons.drawAnchor(in: anchorRect, color: anchorColor)
            x += iconSize

            switch presentation {
            case .needsFixing:
                x += 4
                let badgeSize: CGFloat = 14
                let badgeRect = CGRect(
                    x: x,
                    y: (bounds.height - badgeSize) / 2,
                    width: badgeSize,
                    height: badgeSize
                )
                Tokens.Colors.menuBadgeBackgroundNS.setFill()
                NSBezierPath(ovalIn: badgeRect).fill()
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: NSFont.systemFont(ofSize: 10.5, weight: .bold),
                    .foregroundColor: Tokens.Colors.menuBadgeTextNS,
                ]
                let str = "!" as NSString
                let s = str.size(withAttributes: attrs)
                str.draw(
                    at: CGPoint(
                        x: badgeRect.midX - s.width / 2,
                        y: badgeRect.midY - s.height / 2 + 0.3
                    ),
                    withAttributes: attrs
                )

            case .paused(let count):
                x += 4
                let bellRect = CGRect(x: x, y: (bounds.height - 12) / 2, width: 12, height: 12)
                WatchkeeperIcons.drawBellSlash(in: bellRect, color: mutedFgColor)
                x += 12
                if count > 0 {
                    x += gap
                    drawPill(
                        title: "\(count)",
                        x: x,
                        width: pillWidth,
                        height: bounds.height,
                        font: pillFont,
                        dimmed: true
                    )
                }

            case .quiet(let count):
                x += 4
                let moonRect = CGRect(x: x, y: (bounds.height - 12) / 2, width: 12, height: 12)
                let moonColor = appearance == .dark ? Tokens.Colors.quietIconNS : mutedFgColor
                WatchkeeperIcons.drawMoon(in: moonRect, color: moonColor)
                x += 12
                if count > 0 {
                    x += gap
                    drawPill(
                        title: "\(count)",
                        x: x,
                        width: pillWidth,
                        height: bounds.height,
                        font: pillFont,
                        dimmed: true
                    )
                }

            case .waiting(let count, let wait):
                x += gap
                drawPill(
                    title: "\(count)",
                    x: x,
                    width: pillWidth,
                    height: bounds.height,
                    font: pillFont,
                    dimmed: false
                )
                x += pillWidth
                if let wait {
                    x += 4
                    let waitColor = appearance == .dark ? Tokens.Colors.menuWaitDarkNS : Tokens.Colors.menuWaitLightNS
                    let attrs: [NSAttributedString.Key: Any] = [
                        .font: textFont,
                        .foregroundColor: waitColor,
                    ]
                    let str = wait as NSString
                    let s = str.size(withAttributes: attrs)
                    str.draw(at: CGPoint(x: x, y: (bounds.height - s.height) / 2), withAttributes: attrs)
                }

            case .done(let count):
                x += gap
                let doneColor = appearance == .dark ? Tokens.Colors.menuDoneDarkNS : Tokens.Colors.menuDoneLightNS
                let checkRect = CGRect(x: x, y: (bounds.height - 11) / 2, width: 11, height: 11)
                WatchkeeperIcons.drawCheckmark(in: checkRect, color: doneColor)
                x += 14
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: pillFont,
                    .foregroundColor: doneColor,
                ]
                let str = "\(count)" as NSString
                let s = str.size(withAttributes: attrs)
                str.draw(at: CGPoint(x: x, y: (bounds.height - s.height) / 2), withAttributes: attrs)

            case .open(let count):
                x += 4
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: textFont,
                    .foregroundColor: fgColor,
                ]
                let str = "\(count)" as NSString
                let s = str.size(withAttributes: attrs)
                str.draw(at: CGPoint(x: x, y: (bounds.height - s.height) / 2), withAttributes: attrs)

            case .clear:
                break
            }
            return true
        }
        image.isTemplate = false
        return image
    }

    private static func drawPill(
        title: String,
        x: CGFloat,
        width: CGFloat,
        height: CGFloat,
        font: NSFont,
        dimmed: Bool
    ) {
        let h = Tokens.Sizes.menuPillHeight
        let rect = CGRect(x: x, y: (height - h) / 2, width: width, height: h)
        let bg = dimmed
            ? Tokens.Colors.menuPillBackgroundNS.withAlphaComponent(0.55)
            : Tokens.Colors.menuPillBackgroundNS
        bg.setFill()
        NSBezierPath(
            roundedRect: rect,
            xRadius: Tokens.Sizes.menuPillRadius,
            yRadius: Tokens.Sizes.menuPillRadius
        ).fill()

        let attrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: Tokens.Colors.menuPillTextNS,
        ]
        let str = title as NSString
        let s = str.size(withAttributes: attrs)
        str.draw(
            at: CGPoint(x: rect.midX - s.width / 2, y: rect.midY - s.height / 2),
            withAttributes: attrs
        )
    }
}

/// SwiftUI view rendering all 7 `m1` menu bar states in light and dark strips for snapshot verification.
public struct StatusItemCatalogView: View {
    public let now: Int64

    public init(now: Int64 = 1_760_000_000) {
        self.now = now
    }

    private var entries: [(label: String, presentation: StatusItemPresentation)] {
        [
            ("Needs fixing (!)", .needsFixing(count: 1)),
            ("Paused + waiting", .paused(waitingCount: 2)),
            ("Quiet + waiting", .quiet(waitingCount: 1)),
            ("Waiting + stale", .waiting(count: 2, longestStaleWait: "18m")),
            ("Done only", .done(count: 1)),
            ("Open only", .open(count: 2)),
            ("Clear (idle)", .clear),
        ]
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Menu bar icon — M1 states (light & dark)")
                .font(.system(size: Tokens.TypeScale.popoverTitle, weight: .semibold))
                .foregroundColor(Tokens.Colors.text)

            ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                HStack(spacing: 12) {
                    Text(entry.label)
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Tokens.Colors.textMuted)
                        .frame(width: 120, alignment: .leading)

                    strip(presentation: entry.presentation, appearance: .light)
                    strip(presentation: entry.presentation, appearance: .dark)
                }
            }
        }
        .padding(Tokens.Sizes.popoverPadding)
        .frame(width: 460)
        .background(Tokens.Colors.popover)
    }

    @ViewBuilder
    private func strip(presentation: StatusItemPresentation, appearance: MenuBarAppearance) -> some View {
        let img = StatusItemRenderer.render(presentation: presentation, appearance: appearance)
        HStack {
            Image(nsImage: img)
        }
        .padding(.horizontal, 10)
        .frame(height: 28)
        .background(appearance == .dark ? Color(hex: 0x1F1F23) : Color(hex: 0xE7E7EC))
        .cornerRadius(Tokens.Radii.strip)
    }
}
