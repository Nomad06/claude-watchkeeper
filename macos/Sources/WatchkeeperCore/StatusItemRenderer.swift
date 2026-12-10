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

/// What the status item shows (`m1`). First match wins (native plan Part A item 6):
/// 1. needs fixing: red `!` when the agent can't be reached or a problem is an `error`
///    (warn and info problems never turn the icon red)
/// 2. paused: bell with a slash, plus the amber pill when someone waits
/// 3. quiet hours: moon, plus the pill
/// 4. waiting: the amber pill, plus the longest wait once the oldest waiting session is stale
/// 5. done: green check and count, when only done sessions are left to look at
/// 6. open: the plain count of open sessions
/// 7. clear: the anchor alone
public enum StatusItemPresentation: Sendable, Equatable {
    case needsFixing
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

        if !agentReachable || snapshot.problems.contains(where: \.isError) {
            return .needsFixing
        }
        if let pausedUntil = snapshot.signals.pausedUntil, pausedUntil > now {
            return .paused(waitingCount: waitingCount)
        }
        if let quietUntil = snapshot.signals.quietUntil, quietUntil > now {
            return .quiet(waitingCount: waitingCount)
        }
        if waitingCount > 0 {
            // The longest wait shows only when the oldest waiting session is stale (tokens
            // `menu_bar.longest_wait.when`).
            let oldest = waitingSessions.filter { $0.since != nil }.min { ($0.since ?? 0) < ($1.since ?? 0) }
            let wait = oldest.flatMap { s in s.stale ? s.since.map { Format.age(seconds: now - $0) } : nil }
            return .waiting(count: waitingCount, longestStaleWait: wait)
        }
        if doneCount > 0 {
            return .done(count: doneCount)
        }
        if !snapshot.sessions.isEmpty {
            return .open(count: snapshot.sessions.count)
        }
        return .clear
    }

    public var accessibilityLabel: String {
        switch self {
        case .needsFixing:
            return "Watchkeeper, needs fixing"
        case .paused(let count):
            return count > 0 ? "Watchkeeper, pings paused, \(count) waiting" : "Watchkeeper, pings paused"
        case .quiet(let count):
            return count > 0 ? "Watchkeeper, quiet hours, \(count) waiting" : "Watchkeeper, quiet hours"
        case .waiting(let count, let wait):
            let base = "Watchkeeper, \(count) waiting on you"
            return wait.map { "\(base), longest \($0)" } ?? base
        case .done(let count):
            return "Watchkeeper, \(count) done"
        case .open(let count):
            return count == 1 ? "Watchkeeper, 1 session open" : "Watchkeeper, \(count) sessions open"
        case .clear:
            return "Watchkeeper"
        }
    }
}

/// Draws the status item (`m1`, tokens `native.menu_bar`). The anchor alone is a template image
/// (plan §4 M4, RF-21), so the menu bar tints it. With other parts the image can't be a template,
/// because the pill, wait, check and badge keep their token colors; there the anchor, count and
/// side icons are drawn in the menu bar's own label color, as a template would be.
public enum StatusItemRenderer {
    public static func render(
        presentation: StatusItemPresentation,
        appearance: MenuBarAppearance
    ) -> NSImage {
        let height: CGFloat = 22
        let pad: CGFloat = 2
        let gap = Tokens.Sizes.menuGap
        let fg = labelColor(appearance)
        let pillFont = NSFont.systemFont(ofSize: Tokens.TypeScale.menuPillFont, weight: Tokens.TypeScale.menuPillWeight)
        let waitFont = NSFont.systemFont(ofSize: Tokens.TypeScale.menuWaitFont, weight: Tokens.TypeScale.menuWaitWeight)
        let doneFont = NSFont.systemFont(ofSize: Tokens.TypeScale.menuDoneFont, weight: Tokens.TypeScale.menuDoneWeight)
        let openFont = NSFont.systemFont(ofSize: Tokens.TypeScale.menuOpenFont, weight: Tokens.TypeScale.menuOpenWeight)
        let badgeFont = NSFont.systemFont(ofSize: Tokens.TypeScale.menuBadgeFont, weight: Tokens.TypeScale.menuBadgeWeight)
        let waitColor = appearance == .dark ? Tokens.Colors.menuWaitDarkNS : Tokens.Colors.menuWaitLightNS
        let doneColor = appearance == .dark ? Tokens.Colors.menuDoneDarkNS : Tokens.Colors.menuDoneLightNS

        // Lay out the parts left to right after the anchor, then draw them.
        enum Part {
            case sideIcon(Path)
            case pill(String)
            case text(String, NSFont, NSColor)
            case check
            case badge
        }
        var parts: [Part] = []
        switch presentation {
        case .needsFixing:
            parts = [.badge]
        case .paused(let n):
            parts = [.sideIcon(IconPaths.bellSlash)] + (n > 0 ? [.pill("\(n)")] : [])
        case .quiet(let n):
            parts = [.sideIcon(IconPaths.moon)] + (n > 0 ? [.pill("\(n)")] : [])
        case .waiting(let n, let wait):
            parts = [.pill("\(n)")] + (wait.map { [.text($0, waitFont, waitColor)] } ?? [])
        case .done(let n):
            parts = [.check, .text("\(n)", doneFont, doneColor)]
        case .open(let n):
            parts = [.text("\(n)", openFont, fg)]
        case .clear:
            parts = []
        }

        func width(_ p: Part) -> CGFloat {
            switch p {
            case .sideIcon: return Tokens.Sizes.menuSideIcon
            case .pill(let t): return pillWidth(t, font: pillFont)
            case .text(let t, let f, _): return ceil((t as NSString).size(withAttributes: [.font: f]).width)
            case .check: return Tokens.Sizes.menuDoneGlyph
            case .badge: return Tokens.Sizes.menuBadge
            }
        }

        let icon = Tokens.Sizes.menuBarIcon
        let total = pad + icon + parts.reduce(0) { $0 + gap + width($1) } + pad
        // A template keeps only the alpha, so the anchor alone is drawn opaque and the menu bar
        // tints it; with other parts it is drawn in the label color itself.
        let isTemplate = parts.isEmpty
        let anchorColor = isTemplate ? NSColor.black : fg
        let image = NSImage(size: NSSize(width: ceil(total), height: height), flipped: false) { bounds in
            var x = pad
            IconDrawing.stroke(
                IconPaths.anchor, box: 16,
                in: CGRect(x: x, y: (bounds.height - icon) / 2, width: icon, height: icon),
                lineWidth: Tokens.Sizes.menuIconStroke, color: anchorColor
            )
            x += icon
            for part in parts {
                x += gap
                let w = width(part)
                switch part {
                case .sideIcon(let path):
                    let side = Tokens.Sizes.menuSideIcon
                    IconDrawing.stroke(
                        path, box: 16,
                        in: CGRect(x: x, y: (bounds.height - side) / 2, width: side, height: side),
                        lineWidth: Tokens.Sizes.menuSideIconStroke, color: fg
                    )
                case .pill(let t):
                    let h = Tokens.Sizes.menuPillHeight
                    let rect = CGRect(x: x, y: (bounds.height - h) / 2, width: w, height: h)
                    Tokens.Colors.menuPillBackgroundNS.setFill()
                    NSBezierPath(roundedRect: rect, xRadius: Tokens.Sizes.menuPillRadius, yRadius: Tokens.Sizes.menuPillRadius).fill()
                    drawCentered(t, font: pillFont, color: Tokens.Colors.menuPillTextNS, in: rect)
                case .text(let t, let f, let c):
                    drawCentered(t, font: f, color: c, in: CGRect(x: x, y: 0, width: w, height: bounds.height))
                case .check:
                    let g = Tokens.Sizes.menuDoneGlyph
                    IconDrawing.stroke(
                        IconPaths.check, box: 12,
                        in: CGRect(x: x, y: (bounds.height - g) / 2, width: g, height: g),
                        lineWidth: 2, color: doneColor
                    )
                case .badge:
                    let b = Tokens.Sizes.menuBadge
                    let rect = CGRect(x: x, y: (bounds.height - b) / 2, width: b, height: b)
                    Tokens.Colors.menuBadgeBackgroundNS.setFill()
                    NSBezierPath(ovalIn: rect).fill()
                    drawCentered(Tokens.Glyphs.needsFixing, font: badgeFont, color: Tokens.Colors.menuBadgeTextNS, in: rect)
                }
                x += w
            }
            return true
        }
        image.isTemplate = isTemplate
        image.accessibilityDescription = presentation.accessibilityLabel
        return image
    }

    /// The menu bar's label color for this appearance, the color a template image gets.
    public static func labelColor(_ appearance: MenuBarAppearance) -> NSColor {
        let name: NSAppearance.Name = appearance == .dark ? .darkAqua : .aqua
        var color = NSColor.labelColor
        NSAppearance(named: name)?.performAsCurrentDrawingAppearance {
            color = NSColor.labelColor.usingColorSpace(.sRGB) ?? NSColor.labelColor
        }
        return color
    }

    static func pillWidth(_ title: String, font: NSFont) -> CGFloat {
        let text = (title as NSString).size(withAttributes: [.font: font]).width
        return max(Tokens.Sizes.menuPillMinWidth, ceil(text + 2 * Tokens.Sizes.menuPillPaddingX))
    }

    private static func drawCentered(_ text: String, font: NSFont, color: NSColor, in rect: CGRect) {
        let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
        let str = text as NSString
        let size = str.size(withAttributes: attrs)
        str.draw(at: CGPoint(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2), withAttributes: attrs)
    }
}
