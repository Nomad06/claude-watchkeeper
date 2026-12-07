import SwiftUI
@testable import WatchkeeperCore

/// The n2 board (`docs/design/menubar/n2-desktop-notifications.html`) drawn
/// from the composer's output in `Fixtures/n2-banners.json`. Words come from
/// the agent; buttons come from the categories the app registers; tiles come
/// from `BannerContentSpec` and the tokens.
struct N2Board: View {
    let cards: [String: NotificationFixtures.Card]

    init(cards: [NotificationFixtures.Card]) {
        self.cards = Dictionary(uniqueKeysWithValues: cards.map { ($0.card, $0) })
    }

    private static let boardBackground = Color(hex: 0x4B5563)
    private static let boardText = Color(hex: 0xF2F0EB)
    private static let boardMeta = Color(hex: 0xD2D6DC)

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Desktop notifications")
                    .font(.system(size: 26, weight: .semibold))
                    .foregroundColor(Self.boardText)
                Text("Title says who and what. The line under it says what the session is for, then how long it has waited and what comes next.")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Self.boardMeta)
            }

            HStack(alignment: .top, spacing: 28) {
                VStack(alignment: .leading, spacing: 20) {
                    card("needs-you", "Needs you", "first ping after 10m")
                    card("question", "Question known", "from the last reply")
                    card("permission", "Permission prompt", "Show opens the session")
                }
                .frame(width: 381)
                VStack(alignment: .leading, spacing: 20) {
                    card("blocked", "Blocked", "needs something only you can give")
                    card("reminder", "Reminder at 30m", "replaces the earlier banner, silent")
                    card("focus", "Last reminder at 90m", "a Through Focus step")
                }
                .frame(width: 381)
                VStack(alignment: .leading, spacing: 20) {
                    card("finished", "Finished", "only if turned on, once")
                    card("minimal", "Folder only", "when message detail is \"Folder only\"", buttons: false)
                    card("several", "Several at once", "one stack, newest on top", stacked: true)
                }
                .frame(width: 381)
            }
            HStack(alignment: .top, spacing: 28) {
                card("needs-you", "Dark appearance", nil, dark: true, buttons: false)
                    .frame(width: 381)
                linuxCard
                    .frame(width: 381)
                rulesCard
                    .frame(width: 381)
            }
        }
        .padding(.horizontal, 40)
        .padding(.vertical, 32)
        .frame(width: 1280, alignment: .topLeading)
        .background(Self.boardBackground)
    }

    private func label(_ title: String, _ meta: String?) -> some View {
        HStack(spacing: 5) {
            Text(title)
                .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                .foregroundColor(Self.boardText)
            if let meta {
                Text("· \(meta)")
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Self.boardMeta)
            }
        }
    }

    @ViewBuilder
    private func card(
        _ name: String,
        _ title: String,
        _ meta: String?,
        dark: Bool = false,
        buttons: Bool = true,
        stacked: Bool = false
    ) -> some View {
        if let c = cards[name] {
            VStack(alignment: .leading, spacing: 10) {
                label(title, meta)
                BannerCardPreview(
                    payload: c.banner,
                    capability: BannerCapability(canJump: true, canAttach: true),
                    showButtons: buttons,
                    dark: dark,
                    trailingMeta: stacked ? "\(c.banner.body.components(separatedBy: " · ").count) notifications" : "now",
                    stacked: stacked
                )
            }
        }
    }

    @ViewBuilder
    private var linuxCard: some View {
        if let c = cards["needs-you"] {
            VStack(alignment: .leading, spacing: 10) {
                label("Linux", "same words")
                // notify-send: the desktop draws it (GNOME colours from the
                // design). No buttons: actions need a D-Bus listener.
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        AnchorIcon(size: 14, color: Tokens.Colors.accent)
                        Text("Watchkeeper · now")
                            .font(.system(size: 12))
                            .foregroundColor(Color(hex: 0xC8C8C8))
                    }
                    Text(c.banner.title)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundColor(Color(hex: 0xF2F2F2))
                    Text(c.linuxBody)
                        .font(.system(size: Tokens.TypeScale.body))
                        .foregroundColor(Color(hex: 0xD6D6D6))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(hex: 0x2E2E2E))
                .cornerRadius(12)
            }
        }
    }

    private var rulesCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Rules")
                .font(.system(size: Tokens.TypeScale.body, weight: .semibold))
                .foregroundColor(Self.boardText)
            ForEach([
                "Clicking a banner jumps to the session's terminal.",
                "One stack per session: a reminder replaces the earlier banner.",
                "Sound on the first ping only. The last reminder may break through Focus.",
                "Replying anywhere removes the session's banners.",
            ], id: \.self) { line in
                Text(line)
                    .font(.system(size: Tokens.TypeScale.body))
                    .foregroundColor(Self.boardText)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.black.opacity(0.25))
        .cornerRadius(Tokens.Notification.bannerLightRadius)
    }
}

/// One Mac banner as Notification Center draws it, light or dark.
struct BannerCardPreview: View {
    let payload: BannerPayload
    var capability = BannerCapability()
    var showButtons = true
    var dark = false
    var trailingMeta = "now"
    var stacked = false

    private var spec: BannerContentSpec {
        BannerContentSpec.from(payload: payload, isDark: dark, capability: capability)
    }

    var body: some View {
        let spec = spec
        let bg = dark ? Tokens.Notification.bannerDarkBackground : Tokens.Notification.bannerLightBackground
        let titleColor = dark ? Tokens.Notification.bannerDarkTitle : Tokens.Notification.bannerLightTitle
        let bodyColor = dark ? Tokens.Notification.bannerDarkBody : Tokens.Notification.bannerLightBody
        let metaColor = dark ? Tokens.Notification.bannerDarkMeta : Tokens.Notification.bannerLightMeta
        let buttons = showButtons ? spec.category.actions.map(\.title) : []

        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 10) {
                RoundedRectangle(cornerRadius: Tokens.Notification.appIconRadius)
                    .fill(Tokens.Notification.appIconBackground)
                    .frame(width: 34, height: 34)
                    .overlay(AnchorIcon(size: 19, color: Tokens.Colors.accent))

                VStack(alignment: .leading, spacing: 3) {
                    HStack {
                        Text("Watchkeeper")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundColor(metaColor)
                        Spacer()
                        Text(trailingMeta)
                            .font(.system(size: 11.5))
                            .foregroundColor(metaColor)
                    }
                    Text(spec.title)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundColor(titleColor)
                        .fixedSize(horizontal: false, vertical: true)
                    if let sub = spec.subtitle {
                        Text(sub)
                            .font(
                                spec.category == .permission
                                    ? .system(size: Tokens.TypeScale.bodySmall, design: .monospaced)
                                    : .system(size: Tokens.TypeScale.body)
                            )
                            .foregroundColor(titleColor)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if !spec.body.isEmpty {
                        Text(spec.body)
                            .font(.system(size: Tokens.TypeScale.body))
                            .foregroundColor(bodyColor)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                if let tile = spec.tileKind {
                    StateTile(kind: tile)
                }
            }

            if !buttons.isEmpty {
                HStack(spacing: 6) {
                    ForEach(buttons, id: \.self) { title in
                        Text(title)
                            .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                            .foregroundColor(Tokens.Notification.bannerLightTitle)
                            .frame(maxWidth: .infinity)
                            .frame(height: 27)
                            .background(Tokens.Notification.bannerLightButton)
                            .cornerRadius(8)
                    }
                }
            }
        }
        .padding(12)
        .background(bg)
        .cornerRadius(Tokens.Notification.bannerLightRadius)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Notification.bannerLightRadius)
                .stroke(dark ? Tokens.Notification.bannerDarkBorder : Color.clear, lineWidth: 1)
        )
        .background(alignment: .bottom) {
            if stacked {
                RoundedRectangle(cornerRadius: Tokens.Notification.bannerLightRadius)
                    .fill(Tokens.Notification.bannerLightButton)
                    .padding(.horizontal, 14)
                    .frame(height: 30)
                    .offset(y: 10)
            }
        }
    }
}

/// The state tile the app attaches, drawn by the same renderer.
private struct StateTile: View {
    let kind: StateTileKind

    var body: some View {
        if let data = StateTileRenderer.renderPNGData(kind: kind), let image = NSImage(data: data) {
            Image(nsImage: image)
                .resizable()
                .frame(width: 34, height: 34)
        }
    }
}
