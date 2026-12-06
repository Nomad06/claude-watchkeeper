import AppKit
import SwiftUI

/// Pure vector shapes matching `docs/design/icons/*.svg`.
public enum WatchkeeperIcons {
    /// Draws the 16x16 anchor glyph into the current graphics context inside `rect`.
    public static func drawAnchor(in rect: CGRect, color: NSColor) {
        color.setStroke()
        let sx = rect.width / 16.0
        let sy = rect.height / 16.0
        let tx: (CGFloat) -> CGFloat = { rect.minX + $0 * sx }
        // Flip Y for AppKit coordinates only when called from unflipped NSImage.
        let ty: (CGFloat) -> CGFloat = { rect.maxY - $0 * sy }

        let lineWidth = 1.4 * min(sx, sy)

        let ring = NSBezierPath(
            ovalIn: CGRect(
                x: tx(8.0 - 1.5),
                y: ty(2.9 + 1.5),
                width: 3.0 * sx,
                height: 3.0 * sy
            )
        )
        ring.lineWidth = lineWidth
        ring.stroke()

        let stem = NSBezierPath()
        stem.lineWidth = lineWidth
        stem.lineCapStyle = .round
        stem.lineJoinStyle = .round
        stem.move(to: CGPoint(x: tx(8.0), y: ty(4.4)))
        stem.line(to: CGPoint(x: tx(8.0), y: ty(14.0)))
        stem.move(to: CGPoint(x: tx(5.0), y: ty(6.8)))
        stem.line(to: CGPoint(x: tx(11.0), y: ty(6.8)))
        stem.stroke()

        // M2.8 10.2 c 1 2.4 3 3.8 5.2 3.8 s 4.2 -1.4 5.2 -3.8
        // In SVG coordinates: p0=(2.8,10.2), c1=(3.8,12.6), c2=(5.8,14.0), p1=(8.0,14.0),
        // mirrored s-curve c3=(10.2,14.0), c4=(12.2,12.6), p2=(13.2,10.2).
        let flukes = NSBezierPath()
        flukes.lineWidth = lineWidth
        flukes.lineCapStyle = .round
        flukes.lineJoinStyle = .round
        flukes.move(to: CGPoint(x: tx(2.8), y: ty(10.2)))
        flukes.curve(
            to: CGPoint(x: tx(8.0), y: ty(14.0)),
            controlPoint1: CGPoint(x: tx(3.8), y: ty(12.6)),
            controlPoint2: CGPoint(x: tx(5.8), y: ty(14.0))
        )
        flukes.curve(
            to: CGPoint(x: tx(13.2), y: ty(10.2)),
            controlPoint1: CGPoint(x: tx(10.2), y: ty(14.0)),
            controlPoint2: CGPoint(x: tx(12.2), y: ty(12.6))
        )
        flukes.stroke()
    }

    public static func drawCheckmark(in rect: CGRect, color: NSColor) {
        color.setStroke()
        let sx = rect.width / 12.0
        let sy = rect.height / 12.0
        let path = NSBezierPath()
        path.lineWidth = 1.8 * min(sx, sy)
        path.lineCapStyle = .round
        path.lineJoinStyle = .round
        path.move(to: CGPoint(x: rect.minX + 2.0 * sx, y: rect.maxY - 6.5 * sy))
        path.line(to: CGPoint(x: rect.minX + 4.8 * sx, y: rect.maxY - 9.0 * sy))
        path.line(to: CGPoint(x: rect.minX + 10.0 * sx, y: rect.maxY - 3.0 * sy))
        path.stroke()
    }

    public static func drawMoon(in rect: CGRect, color: NSColor) {
        color.setFill()
        let inset = rect.insetBy(dx: 1.5, dy: 1.5)
        let path = NSBezierPath()
        let cx = inset.midX
        let cy = inset.midY
        let r = min(inset.width, inset.height) / 2.0
        path.appendArc(
            withCenter: CGPoint(x: cx, y: cy),
            radius: r,
            startAngle: 55,
            endAngle: 315,
            clockwise: false
        )
        path.appendArc(
            withCenter: CGPoint(x: cx + r * 0.45, y: cy + r * 0.2),
            radius: r * 0.78,
            startAngle: 300,
            endAngle: 70,
            clockwise: true
        )
        path.close()
        path.fill()
    }

    public static func drawBellSlash(in rect: CGRect, color: NSColor) {
        color.setStroke()
        let sx = rect.width / 12.0
        let sy = rect.height / 12.0
        let px: (CGFloat) -> CGFloat = { rect.minX + $0 * sx }
        let py: (CGFloat) -> CGFloat = { rect.maxY - $0 * sy }

        let bell = NSBezierPath()
        bell.lineWidth = 1.3 * min(sx, sy)
        bell.lineCapStyle = .round
        bell.lineJoinStyle = .round
        bell.move(to: CGPoint(x: px(2.5), y: py(8.5)))
        bell.line(to: CGPoint(x: px(3.4), y: py(5.0)))
        bell.curve(
            to: CGPoint(x: px(6.0), y: py(2.2)),
            controlPoint1: CGPoint(x: px(3.5), y: py(3.2)),
            controlPoint2: CGPoint(x: px(4.6), y: py(2.2))
        )
        bell.curve(
            to: CGPoint(x: px(8.6), y: py(5.0)),
            controlPoint1: CGPoint(x: px(7.4), y: py(2.2)),
            controlPoint2: CGPoint(x: px(8.5), y: py(3.2))
        )
        bell.line(to: CGPoint(x: px(9.5), y: py(8.5)))
        bell.line(to: CGPoint(x: px(2.5), y: py(8.5)))
        bell.stroke()

        let slash = NSBezierPath()
        slash.lineWidth = 1.4 * min(sx, sy)
        slash.lineCapStyle = .round
        slash.move(to: CGPoint(x: px(2.0), y: py(10.0)))
        slash.line(to: CGPoint(x: px(10.0), y: py(2.0)))
        slash.stroke()
    }
}

/// SwiftUI 16x16 Anchor shape matching `docs/design/icons/anchor.svg`.
public struct AnchorShape: Shape {
    public init() {}

    public func path(in rect: CGRect) -> Path {
        let sx = rect.width / 16.0
        let sy = rect.height / 16.0
        let pt: (CGFloat, CGFloat) -> CGPoint = { x, y in
            CGPoint(x: rect.minX + x * sx, y: rect.minY + y * sy)
        }
        var p = Path()
        p.addEllipse(in: CGRect(
            x: rect.minX + (8.0 - 1.5) * sx,
            y: rect.minY + (2.9 - 1.5) * sy,
            width: 3.0 * sx,
            height: 3.0 * sy
        ))
        p.move(to: pt(8.0, 4.4))
        p.addLine(to: pt(8.0, 14.0))
        p.move(to: pt(5.0, 6.8))
        p.addLine(to: pt(11.0, 6.8))
        p.move(to: pt(2.8, 10.2))
        p.addCurve(to: pt(8.0, 14.0), control1: pt(3.8, 12.6), control2: pt(5.8, 14.0))
        p.addCurve(to: pt(13.2, 10.2), control1: pt(10.2, 14.0), control2: pt(12.2, 12.6))
        return p
    }
}

public struct AnchorIcon: View {
    public var size: CGFloat
    public var color: Color

    public init(size: CGFloat = Tokens.Sizes.menuBarIcon, color: Color = Tokens.Colors.text) {
        self.size = size
        self.color = color
    }

    public var body: some View {
        AnchorShape()
            .stroke(color, style: StrokeStyle(lineWidth: 1.4 * (size / 16.0), lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
    }
}

/// SwiftUI 12x12 state glyph matching `docs/design/icons/state-*.svg`.
public struct StateGlyphView: View {
    public let state: SessionState
    public var size: CGFloat
    public var animate: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pulsing = false

    public init(state: SessionState, size: CGFloat = Tokens.Sizes.stateGlyph, animate: Bool = true) {
        self.state = state
        self.size = size
        self.animate = animate
    }

    public var body: some View {
        let sx = size / 12.0
        Group {
            switch state {
            case .needsYou:
                TriangleShape()
                    .fill(Tokens.Colors.stateNeedsYou)
            case .blocked:
                RoundedRectangle(cornerRadius: 1.0 * sx)
                    .fill(Tokens.Colors.stateBlocked)
                    .padding(2.0 * sx)
            case .done:
                CheckmarkShape()
                    .stroke(
                        Tokens.Colors.stateDone,
                        style: StrokeStyle(lineWidth: 2.0 * sx, lineCap: .round, lineJoin: .round)
                    )
            case .idle:
                Circle()
                    .strokeBorder(Tokens.Colors.stateIdle, lineWidth: 1.6 * sx)
                    .padding(1.2 * sx)
            case .working:
                Circle()
                    .fill(Tokens.Colors.stateWorking)
                    .padding(2.0 * sx)
                    .opacity(animate && !reduceMotion && pulsing ? 0.45 : 1.0)
                    .onAppear {
                        guard animate, !reduceMotion else { return }
                        withAnimation(.easeInOut(duration: 1.1).repeatForever(autoreverses: true)) {
                            pulsing = true
                        }
                    }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

private struct TriangleShape: Shape {
    func path(in rect: CGRect) -> Path {
        let sx = rect.width / 12.0
        let sy = rect.height / 12.0
        var p = Path()
        p.move(to: CGPoint(x: rect.minX + 6.0 * sx, y: rect.minY + 1.5 * sy))
        p.addLine(to: CGPoint(x: rect.minX + 11.0 * sx, y: rect.minY + 10.5 * sy))
        p.addLine(to: CGPoint(x: rect.minX + 1.0 * sx, y: rect.minY + 10.5 * sy))
        p.closeSubpath()
        return p
    }
}

private struct CheckmarkShape: Shape {
    func path(in rect: CGRect) -> Path {
        let sx = rect.width / 12.0
        let sy = rect.height / 12.0
        var p = Path()
        p.move(to: CGPoint(x: rect.minX + 2.0 * sx, y: rect.minY + 6.5 * sy))
        p.addLine(to: CGPoint(x: rect.minX + 4.8 * sx, y: rect.minY + 9.0 * sy))
        p.addLine(to: CGPoint(x: rect.minX + 10.0 * sx, y: rect.minY + 3.0 * sy))
        return p
    }
}
