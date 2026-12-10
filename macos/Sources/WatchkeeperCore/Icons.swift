import AppKit
import SwiftUI

/// The icons of `docs/design/menubar` as paths in their own view box (y down), shared by the
/// SwiftUI views and the status item image.
public enum IconPaths {
    /// `icons/anchor.svg`, 16 box.
    public static let anchor: Path = {
        var p = Path()
        p.addEllipse(in: CGRect(x: 6.5, y: 1.4, width: 3, height: 3))
        p.move(to: CGPoint(x: 8, y: 4.4))
        p.addLine(to: CGPoint(x: 8, y: 14))
        p.move(to: CGPoint(x: 5, y: 6.8))
        p.addLine(to: CGPoint(x: 11, y: 6.8))
        p.move(to: CGPoint(x: 2.8, y: 10.2))
        p.addCurve(to: CGPoint(x: 8, y: 14), control1: CGPoint(x: 3.8, y: 12.6), control2: CGPoint(x: 5.8, y: 14))
        p.addCurve(to: CGPoint(x: 13.2, y: 10.2), control1: CGPoint(x: 10.2, y: 14), control2: CGPoint(x: 12.2, y: 12.6))
        return p
    }()

    /// The bell's clapper, shared by the bell and the bell with a slash.
    private static func clapper(_ p: inout Path) {
        p.move(to: CGPoint(x: 6.6, y: 13.5))
        p.addQuadCurve(to: CGPoint(x: 9.4, y: 13.5), control: CGPoint(x: 8, y: 15.42))
    }

    /// `M4.5 6.5a3.5 3.5 0 0 1 7 0V9.5l1.5 2H3l1.5-2z M6.6 13.5a1.5 1.5 0 0 0 2.8 0`, 16 box.
    public static let bell: Path = {
        var p = Path()
        p.move(to: CGPoint(x: 4.5, y: 6.5))
        p.addArc(center: CGPoint(x: 8, y: 6.5), radius: 3.5, startAngle: .degrees(180), endAngle: .degrees(360), clockwise: false)
        p.addLine(to: CGPoint(x: 11.5, y: 9.5))
        p.addLine(to: CGPoint(x: 13, y: 11.5))
        p.addLine(to: CGPoint(x: 3, y: 11.5))
        p.addLine(to: CGPoint(x: 4.5, y: 9.5))
        p.closeSubpath()
        clapper(&p)
        return p
    }()

    /// `M4.5 6.5a3.5 3.5 0 0 1 6.2-2.2M11.5 7v2.5l1.5 2H4.6M6.6 13.5a1.5 1.5 0 0 0 2.8 0M2 2l12 12`.
    public static let bellSlash: Path = {
        var p = Path()
        p.move(to: CGPoint(x: 4.5, y: 6.5))
        p.addArc(center: CGPoint(x: 8, y: 6.5), radius: 3.5, startAngle: .degrees(180), endAngle: .degrees(320.83), clockwise: false)
        p.move(to: CGPoint(x: 11.5, y: 7))
        p.addLine(to: CGPoint(x: 11.5, y: 9.5))
        p.addLine(to: CGPoint(x: 13, y: 11.5))
        p.addLine(to: CGPoint(x: 4.6, y: 11.5))
        clapper(&p)
        p.move(to: CGPoint(x: 2, y: 2))
        p.addLine(to: CGPoint(x: 14, y: 14))
        return p
    }()

    /// `M13 9.5A5.5 5.5 0 0 1 6.5 3a5.5 5.5 0 1 0 6.5 6.5z`, 16 box.
    public static let moon: Path = {
        var p = Path()
        p.move(to: CGPoint(x: 13, y: 9.5))
        p.addArc(center: CGPoint(x: 11.886, y: 4.114), radius: 5.5, startAngle: .degrees(78.31), endAngle: .degrees(191.69), clockwise: false)
        p.addArc(center: CGPoint(x: 7.614, y: 8.386), radius: 5.5, startAngle: .degrees(258.31), endAngle: .degrees(11.69), clockwise: true)
        p.closeSubpath()
        return p
    }()

    /// `M2 6.5 4.8 9 10 3`, 12 box.
    public static let check: Path = {
        var p = Path()
        p.move(to: CGPoint(x: 2, y: 6.5))
        p.addLine(to: CGPoint(x: 4.8, y: 9))
        p.addLine(to: CGPoint(x: 10, y: 3))
        return p
    }()

    /// `M6 1.5 11 10.5H1z`, 12 box.
    public static let triangle: Path = {
        var p = Path()
        p.move(to: CGPoint(x: 6, y: 1.5))
        p.addLine(to: CGPoint(x: 11, y: 10.5))
        p.addLine(to: CGPoint(x: 1, y: 10.5))
        p.closeSubpath()
        return p
    }()

    /// `m15 6-6 6 6 6` (left) and `m9 6 6 6-6 6` (right), 24 box.
    public static func chevron(left: Bool) -> Path {
        var p = Path()
        if left {
            p.move(to: CGPoint(x: 15, y: 6))
            p.addLine(to: CGPoint(x: 9, y: 12))
            p.addLine(to: CGPoint(x: 15, y: 18))
        } else {
            p.move(to: CGPoint(x: 9, y: 6))
            p.addLine(to: CGPoint(x: 15, y: 12))
            p.addLine(to: CGPoint(x: 9, y: 18))
        }
        return p
    }

    /// The settings sliders, 24 box.
    public static let sliders: Path = {
        var p = Path()
        let lines: [(CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (4, 21, 4, 14), (4, 10, 4, 3), (12, 21, 12, 12), (12, 8, 12, 3),
            (20, 21, 20, 16), (20, 12, 20, 3), (1, 14, 7, 14), (9, 8, 15, 8), (17, 16, 23, 16),
        ]
        for (x1, y1, x2, y2) in lines {
            p.move(to: CGPoint(x: x1, y: y1))
            p.addLine(to: CGPoint(x: x2, y: y2))
        }
        return p
    }()
}

/// A design icon at a given size: the path scaled from its view box and stroked with the
/// design's stroke width (scaled too, as an SVG does).
public struct StrokeIcon: View {
    let path: Path
    let box: CGFloat
    let size: CGFloat
    let lineWidth: CGFloat
    let color: Color

    public init(_ path: Path, box: CGFloat, size: CGFloat, lineWidth: CGFloat, color: Color) {
        self.path = path
        self.box = box
        self.size = size
        self.lineWidth = lineWidth
        self.color = color
    }

    public var body: some View {
        let s = size / box
        path.applying(CGAffineTransform(scaleX: s, y: s))
            .stroke(color, style: StrokeStyle(lineWidth: lineWidth * s, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

public struct AnchorIcon: View {
    public var size: CGFloat
    public var color: Color
    public var lineWidth: CGFloat

    public init(size: CGFloat = Tokens.Sizes.menuBarIcon, color: Color = Tokens.Colors.accent, lineWidth: CGFloat = 1.5) {
        self.size = size
        self.color = color
        self.lineWidth = lineWidth
    }

    public var body: some View {
        StrokeIcon(IconPaths.anchor, box: 16, size: size, lineWidth: lineWidth, color: color)
    }
}

/// The 12-box state glyphs of `m2` (`docs/design/icons/state-*.svg`).
public struct StateGlyphView: View {
    public let state: SessionState
    public var size: CGFloat
    public var animate: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dimmed = false

    public init(state: SessionState, size: CGFloat = Tokens.Sizes.stateGlyph, animate: Bool = true) {
        self.state = state
        self.size = size
        self.animate = animate
    }

    public var body: some View {
        let s = size / 12
        Group {
            switch state {
            case .needsYou:
                IconPaths.triangle.applying(CGAffineTransform(scaleX: s, y: s)).fill(Tokens.Colors.stateNeedsYou)
            case .blocked:
                Path(roundedRect: CGRect(x: 2 * s, y: 2 * s, width: 8 * s, height: 8 * s), cornerRadius: 1 * s)
                    .fill(Tokens.Colors.stateBlocked)
            case .done:
                IconPaths.check.applying(CGAffineTransform(scaleX: s, y: s))
                    .stroke(Tokens.Colors.stateDone, style: StrokeStyle(lineWidth: 2 * s, lineCap: .round, lineJoin: .round))
            case .idle:
                Path(ellipseIn: CGRect(x: 2 * s, y: 2 * s, width: 8 * s, height: 8 * s))
                    .stroke(Tokens.Colors.stateIdle, lineWidth: 1.6 * s)
            case .working:
                // `m2`: the working dot pulses, opacity 1 to 0.35 over 1.6 s.
                Path(ellipseIn: CGRect(x: 2 * s, y: 2 * s, width: 8 * s, height: 8 * s))
                    .fill(Tokens.Colors.stateWorking)
                    .opacity(dimmed ? 0.35 : 1)
                    .onAppear {
                        guard animate, !reduceMotion else { return }
                        withAnimation(.easeInOut(duration: 0.8).repeatForever(autoreverses: true)) {
                            dimmed = true
                        }
                    }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Draws the design paths into an AppKit image (the status item), whose y axis points up.
public enum IconDrawing {
    public static func stroke(_ path: Path, box: CGFloat, in rect: CGRect, lineWidth: CGFloat, color: NSColor) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let s = rect.width / box
        ctx.saveGState()
        ctx.translateBy(x: rect.minX, y: rect.maxY)
        ctx.scaleBy(x: s, y: -s)
        ctx.addPath(path.cgPath)
        ctx.setStrokeColor(color.cgColor)
        ctx.setLineWidth(lineWidth)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        ctx.strokePath()
        ctx.restoreGState()
    }
}
