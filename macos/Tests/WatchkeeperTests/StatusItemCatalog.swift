import AppKit
import SwiftUI
@testable import WatchkeeperCore

/// Every `m1` row, on the light and the dark menu bar strip. Test-only: the strip colors are
/// `menu_bar.mock_only` in tokens.json, scenery that the app must not build.
struct StatusItemCatalogView: View {
    static let rows: [(label: String, presentation: StatusItemPresentation)] = [
        ("Nothing running", .clear),
        ("Working, nobody waiting", .open(count: 2)),
        ("Someone needs you", .waiting(count: 3, longestStaleWait: nil)),
        ("Waiting too long", .waiting(count: 3, longestStaleWait: "41m")),
        ("Finished work to review", .done(count: 2)),
        ("Notifications paused", .paused(waitingCount: 3)),
        ("Quiet hours", .quiet(waitingCount: 1)),
        ("Needs fixing", .needsFixing),
    ]

    let stripLight: Color
    let stripDark: Color

    init() {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("docs/design/tokens.json")
        let json = (try? Data(contentsOf: url)).flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]
        let mock = ((json?["native"] as? [String: Any])?["menu_bar"] as? [String: Any])?["mock_only"] as? [String: String]
        func hex(_ s: String?) -> UInt32 { UInt32(s?.dropFirst() ?? "000000", radix: 16) ?? 0 }
        stripLight = Color(hex: hex(mock?["strip_light"]))
        stripDark = Color(hex: hex(mock?["strip_dark"]))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Self.rows.indices, id: \.self) { i in
                HStack(spacing: 24) {
                    Text(Self.rows[i].label)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(Color(nsColor: .black))
                        .frame(width: 200, alignment: .leading)
                    strip(Self.rows[i].presentation, .light)
                    strip(Self.rows[i].presentation, .dark)
                }
            }
        }
        .padding(20)
        .background(Color.white)
    }

    /// The menu bar tints a template image with its label color; do the same here, since the
    /// catalog draws the image itself.
    static func asOnMenuBar(_ image: NSImage, _ a: MenuBarAppearance) -> NSImage {
        guard image.isTemplate else { return image }
        let color = StatusItemRenderer.labelColor(a)
        return NSImage(size: image.size, flipped: false) { rect in
            image.draw(in: rect)
            color.set()
            rect.fill(using: .sourceIn)
            return true
        }
    }

    private func strip(_ p: StatusItemPresentation, _ a: MenuBarAppearance) -> some View {
        HStack {
            Spacer(minLength: 0)
            Image(nsImage: Self.asOnMenuBar(StatusItemRenderer.render(presentation: p, appearance: a), a))
        }
        .padding(.horizontal, 12)
        .frame(width: 160, height: 28)
        .background(RoundedRectangle(cornerRadius: Tokens.Radii.strip).fill(a == .light ? stripLight : stripDark))
    }
}
