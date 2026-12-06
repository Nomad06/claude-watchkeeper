import AppKit
import SwiftUI

public enum BannerActionID: String, Sendable, Equatable {
    case jump = "WK_JUMP"
    case mute = "WK_MUTE"
    case show = "WK_SHOW"
    case logbook = "WK_LOGBOOK"
    case reply = "WK_REPLY"
    case allowOnce = "WK_ALLOW_ONCE"
    case deny = "WK_DENY"
}

public enum BannerCategoryID: String, CaseIterable, Sendable, Equatable {
    case session = "WK_SESSION"
    case sessionReply = "WK_SESSION_REPLY"
    case permission = "WK_PERMISSION"
    case permissionAnswer = "WK_PERMISSION_ANSWER"
    case finished = "WK_FINISHED"
    case info = "WK_INFO"

    public var actions: [(id: BannerActionID, title: String)] {
        switch self {
        case .session:
            [(.jump, "Jump"), (.mute, "Mute")]
        case .sessionReply:
            [(.reply, "Reply"), (.jump, "Jump"), (.mute, "Mute")]
        case .permission:
            [(.show, "Show")]
        case .permissionAnswer:
            [(.allowOnce, "Allow once"), (.deny, "Deny"), (.show, "Show")]
        case .finished:
            [(.jump, "Jump"), (.logbook, "Logbook")]
        case .info:
            []
        }
    }
}

public enum StateTileKind: String, Sendable, Equatable, CaseIterable {
    case needsYou = "needs-you"
    case blocked = "blocked"
    case done = "done"
    case needsYouDark = "needs-you-dark"
}

/// Pure representation of a Mac banner before `UNUserNotificationCenter` encoding.
public struct BannerContentSpec: Sendable, Equatable {
    public let requestID: String
    public let threadID: String
    public let sid: String?
    public let title: String
    public let subtitle: String?
    public let body: String
    public let category: BannerCategoryID
    public let soundName: String?
    public let tileKind: StateTileKind?
    /// True when the payload asked for Time Sensitive (mapped to `.active` until entitlement).
    public let requestedTimeSensitive: Bool

    public static func from(payload: BannerPayload, isDark: Bool = false) -> BannerContentSpec {
        let cat = BannerCategoryID(rawValue: payload.category) ?? .session
        let tile: StateTileKind? = switch payload.kind {
        case "several":
            nil
        default:
            switch payload.state {
            case "blocked":
                .blocked
            case "done":
                .done
            default:
                isDark ? .needsYouDark : .needsYou
            }
        }
        let sound: String? = {
            guard let s = payload.sound, !s.isEmpty, s.lowercased() != "none" else { return nil }
            return s
        }()
        return BannerContentSpec(
            requestID: payload.id,
            threadID: payload.thread,
            sid: payload.sid,
            title: Format.clean(payload.title),
            subtitle: payload.subtitle.flatMap {
                let c = Format.clean($0)
                return c.isEmpty ? nil : c
            },
            body: Format.clean(payload.body),
            category: cat,
            soundName: sound,
            tileKind: tile,
            requestedTimeSensitive: payload.level == "time-sensitive"
        )
    }
}

public enum StateTileRenderer {
    public static func renderPNGData(kind: StateTileKind) -> Data? {
        let pxSize = 68
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: pxSize,
            pixelsHigh: pxSize,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .calibratedRGB,
            bytesPerRow: pxSize * 4,
            bitsPerPixel: 32
        ) else {
            return nil
        }
        guard let ctx = NSGraphicsContext(bitmapImageRep: rep) else {
            return nil
        }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = ctx
        let bounds = CGRect(x: 0, y: 0, width: pxSize, height: pxSize)
        let (bg, fg): (NSColor, NSColor) = switch kind {
        case .needsYou:
            (Tokens.Notification.stateTileNeedsYouBgNS, Tokens.Notification.stateTileNeedsYouGlyphNS)
        case .blocked:
            (Tokens.Notification.stateTileBlockedBgNS, Tokens.Notification.stateTileBlockedGlyphNS)
        case .done:
            (Tokens.Notification.stateTileDoneBgNS, Tokens.Notification.stateTileDoneGlyphNS)
        case .needsYouDark:
            (Tokens.Notification.stateTileNeedsYouDarkBgNS, Tokens.Notification.stateTileNeedsYouDarkGlyphNS)
        }

        bg.setFill()
        NSBezierPath(roundedRect: bounds, xRadius: 16, yRadius: 16).fill()

        let glyphRect = bounds.insetBy(dx: 18, dy: 18)
        switch kind {
        case .needsYou, .needsYouDark:
            drawTriangle(in: glyphRect, color: fg)
        case .blocked:
            fg.setFill()
            NSBezierPath(roundedRect: glyphRect.insetBy(dx: 3, dy: 3), xRadius: 3, yRadius: 3).fill()
        case .done:
            WatchkeeperIcons.drawCheckmark(in: glyphRect, color: fg)
        }

        NSGraphicsContext.restoreGraphicsState()
        return rep.representation(using: .png, properties: [:])
    }

    public static func cachedTileURL(kind: StateTileKind) -> URL? {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("watchkeeper-tiles-\(getuid())", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent("\(kind.rawValue).png")
        if FileManager.default.fileExists(atPath: url.path) {
            return url
        }
        guard let data = renderPNGData(kind: kind) else { return nil }
        do {
            try data.write(to: url, options: .atomic)
            return url
        } catch {
            return nil
        }
    }

    private static func drawTriangle(in rect: CGRect, color: NSColor) {
        color.setFill()
        let sx = rect.width / 12.0
        let sy = rect.height / 12.0
        let path = NSBezierPath()
        path.move(to: CGPoint(x: rect.minX + 6.0 * sx, y: rect.minY + 10.5 * sy))
        path.line(to: CGPoint(x: rect.minX + 11.0 * sx, y: rect.minY + 1.5 * sy))
        path.line(to: CGPoint(x: rect.minX + 1.0 * sx, y: rect.minY + 1.5 * sy))
        path.close()
        path.fill()
    }
}

/// SwiftUI `n2` board matching `docs/design/menubar/n2-desktop-notifications.html` (pre-M9 actions).
public struct BannerCatalogView: View {
    public init() {}

    public var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Desktop notifications")
                    .font(.system(size: 24, weight: .semibold))
                    .foregroundColor(Color(hex: 0xF2F0EB))
                Text("Title says who and what. The line under it says what the session is for, how long it has waited, and what comes next.")
                    .font(.system(size: Tokens.TypeScale.bodySmall))
                    .foregroundColor(Color(hex: 0xD2D6DC))
            }

            HStack(alignment: .top, spacing: 18) {
                VStack(spacing: 14) {
                    bannerRow(label: "Needs you", meta: "first ping after 10m", payload: BannerPayload(
                        id: "wk.demo-1", thread: "wk.demo-1", sid: "demo-1",
                        title: "docs needs you", subtitle: "update API reference",
                        body: "Waiting 10m · Next: approve the new endpoint table",
                        category: "WK_SESSION", sound: "Glass", level: "active", state: "needs-you", folder: "docs"
                    ), buttons: ["Jump", "Mute"])

                    bannerRow(label: "Question known", meta: "from last reply", payload: BannerPayload(
                        id: "wk.demo-2", thread: "wk.demo-2", sid: "demo-2",
                        title: "docs needs you", subtitle: nil,
                        body: "Deprecate the old endpoints, or remove them?",
                        category: "WK_SESSION", sound: "Glass", level: "active", state: "needs-you", folder: "docs"
                    ), buttons: ["Jump", "Mute"])

                    bannerRow(label: "Permission prompt", meta: "details before M9", payload: BannerPayload(
                        id: "wk.demo-3", thread: "wk.demo-3", sid: "demo-3",
                        title: "billing wants to run a command", subtitle: "npm run migrate -- --env=staging",
                        body: "upgrade Stripe SDK · waiting 10m",
                        category: "WK_PERMISSION", sound: "Glass", level: "active", state: "blocked", folder: "billing"
                    ), buttons: ["Show"])
                }

                VStack(spacing: 14) {
                    bannerRow(label: "Blocked", meta: "needs user action", payload: BannerPayload(
                        id: "wk.demo-4", thread: "wk.demo-4", sid: "demo-4",
                        title: "infra is blocked", subtitle: "nightly backup job",
                        body: "Waiting 10m · Needs S3 write access",
                        category: "WK_SESSION", sound: "Glass", level: "active", state: "blocked", folder: "infra"
                    ), buttons: ["Jump", "Mute"])

                    bannerRow(label: "Reminder at 30m", meta: "replaces banner, silent", payload: BannerPayload(
                        id: "wk.demo-5", thread: "wk.demo-5", sid: "demo-5",
                        title: "docs is still waiting · 30m", subtitle: "update API reference",
                        body: "Last reminder at 15:50",
                        category: "WK_SESSION", sound: nil, level: "passive", state: "needs-you", folder: "docs"
                    ), buttons: ["Jump", "Mute"])

                    bannerRow(label: "Last reminder at 90m", meta: "breaks through Focus", payload: BannerPayload(
                        id: "wk.demo-6", thread: "wk.demo-6", sid: "demo-6",
                        title: "infra has waited 90m", subtitle: nil,
                        body: "nightly backup job · Needs S3 write access",
                        category: "WK_SESSION", sound: "Glass", level: "time-sensitive", state: "blocked", folder: "infra"
                    ), buttons: ["Jump", "Mute"], showTimeSensitive: true)
                }

                VStack(spacing: 14) {
                    bannerRow(label: "Finished", meta: "only if notify_done=1", payload: BannerPayload(
                        id: "wk.demo-7", thread: "wk.demo-7", sid: "demo-7",
                        title: "web-app finished", subtitle: "fix login redirect",
                        body: "Took 1h 2m · Next: open the PR",
                        category: "WK_FINISHED", sound: "Glass", level: "passive", state: "done", folder: "web-app"
                    ), buttons: ["Jump", "Logbook"])

                    bannerRow(label: "Folder only", meta: "notify_detail=minimal", payload: BannerPayload(
                        id: "wk.demo-8", thread: "wk.demo-8", sid: "demo-8",
                        title: "docs needs you", subtitle: nil,
                        body: "Waiting 10m",
                        category: "WK_SESSION", sound: "Glass", level: "active", state: "needs-you", folder: "docs"
                    ), buttons: [])

                    bannerRow(label: "Dark appearance", meta: "system dark banner", payload: BannerPayload(
                        id: "wk.demo-9", thread: "wk.demo-9", sid: "demo-9",
                        title: "docs needs you", subtitle: "update API reference",
                        body: "Waiting 10m · Next: approve the new endpoint table",
                        category: "WK_SESSION", sound: "Glass", level: "active", state: "needs-you", folder: "docs"
                    ), buttons: [], dark: true)

                    linuxBannerCard
                }
            }
        }
        .padding(24)
        .frame(width: 1080)
        .background(Color(hex: 0x4B5563))
    }

    private func bannerRow(
        label: String,
        meta: String,
        payload: BannerPayload,
        buttons: [String],
        showTimeSensitive: Bool = false,
        dark: Bool = false
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 5) {
                Text(label)
                    .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                    .foregroundColor(Color(hex: 0xF2F0EB))
                Text("· \(meta)")
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Color(hex: 0xD2D6DC))
            }

            BannerCardPreview(
                payload: payload,
                buttons: buttons,
                showTimeSensitive: showTimeSensitive,
                dark: dark
            )
        }
    }

    private var linuxBannerCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 5) {
                Text("Linux")
                    .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                    .foregroundColor(Color(hex: 0xF2F0EB))
                Text("· notify-send")
                    .font(.system(size: Tokens.TypeScale.meta))
                    .foregroundColor(Color(hex: 0xD2D6DC))
            }
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    AnchorIcon(size: 13, color: Tokens.Colors.accent)
                    Text("Watchkeeper · now")
                        .font(.system(size: Tokens.TypeScale.meta))
                        .foregroundColor(Color(hex: 0xC8C8C8))
                }
                Text("docs needs you")
                    .font(.system(size: Tokens.TypeScale.rowTitle, weight: .semibold))
                    .foregroundColor(Color(hex: 0xF2F2F2))
                Text("update API reference · waiting 10m")
                    .font(.system(size: Tokens.TypeScale.bodySmall))
                    .foregroundColor(Color(hex: 0xD6D6D6))
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(hex: 0x2E2E2E))
            .cornerRadius(12)
        }
    }
}

public struct BannerCardPreview: View {
    public let payload: BannerPayload
    public var buttons: [String] = []
    public var showTimeSensitive: Bool = false
    public var dark: Bool = false

    public init(
        payload: BannerPayload,
        buttons: [String] = [],
        showTimeSensitive: Bool = false,
        dark: Bool = false
    ) {
        self.payload = payload
        self.buttons = buttons
        self.showTimeSensitive = showTimeSensitive
        self.dark = dark
    }

    public var body: some View {
        let bg = dark ? Tokens.Notification.bannerDarkBackground : Tokens.Notification.bannerLightBackground
        let titleColor = dark ? Tokens.Notification.bannerDarkTitle : Tokens.Notification.bannerLightTitle
        let bodyColor = dark ? Tokens.Notification.bannerDarkBody : Tokens.Notification.bannerLightBody
        let metaColor = dark ? Tokens.Notification.bannerDarkMeta : Tokens.Notification.bannerLightMeta
        let tileBg = switch payload.state {
        case "blocked": Tokens.Notification.stateTileBlockedBg
        case "done": Tokens.Notification.stateTileDoneBg
        default: dark ? Tokens.Notification.stateTileNeedsYouDarkBg : Tokens.Notification.stateTileNeedsYouBg
        }
        let tileGlyph = SessionState(rawValue: payload.state) ?? .needsYou

        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 10) {
                RoundedRectangle(cornerRadius: Tokens.Notification.appIconRadius)
                    .fill(Tokens.Notification.appIconBackground)
                    .frame(width: 34, height: 34)
                    .overlay(AnchorIcon(size: 19, color: Tokens.Colors.accent))

                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text("Watchkeeper")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundColor(metaColor)
                        Spacer()
                        Text("now")
                            .font(.system(size: 11.5))
                            .foregroundColor(metaColor)
                    }
                    if showTimeSensitive {
                        Text(Tokens.Notification.timeSensitiveText)
                            .font(.system(size: Tokens.Notification.timeSensitiveSize, weight: .bold))
                            .foregroundColor(Tokens.Notification.timeSensitiveColor)
                    }
                    Text(payload.title)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundColor(titleColor)
                        .fixedSize(horizontal: false, vertical: true)
                    if let sub = payload.subtitle, !sub.isEmpty {
                        Text(sub)
                            .font(
                                payload.category == "WK_PERMISSION"
                                    ? .system(size: Tokens.TypeScale.meta, design: .monospaced)
                                    : .system(size: Tokens.TypeScale.body)
                            )
                            .foregroundColor(titleColor)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if !payload.body.isEmpty {
                        Text(payload.body)
                            .font(.system(size: Tokens.TypeScale.bodySmall))
                            .foregroundColor(bodyColor)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                RoundedRectangle(cornerRadius: 8)
                    .fill(tileBg)
                    .frame(width: 34, height: 34)
                    .overlay(StateGlyphView(state: tileGlyph, size: 15, animate: false))
            }

            if !buttons.isEmpty {
                HStack(spacing: 6) {
                    ForEach(buttons, id: \.self) { label in
                        Text(label)
                            .font(.system(size: Tokens.TypeScale.bodySmall, weight: .semibold))
                            .foregroundColor(Tokens.Notification.bannerLightTitle)
                            .frame(maxWidth: .infinity)
                            .frame(height: 26)
                            .background(Tokens.Notification.bannerLightButton)
                            .cornerRadius(8)
                    }
                }
            }
        }
        .padding(11)
        .background(bg)
        .cornerRadius(Tokens.Notification.bannerLightRadius)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Notification.bannerLightRadius)
                .stroke(dark ? Tokens.Notification.bannerDarkBorder : Color.clear, lineWidth: 1)
        )
    }
}
