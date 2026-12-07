import AppKit
import SwiftUI

public enum BannerActionID: String, Sendable, Equatable {
    case jump = "WK_JUMP"
    case mute = "WK_MUTE"
    case show = "WK_SHOW"
    case logbook = "WK_LOGBOOK"
    case copyAttach = "WK_COPY_ATTACH"
}

/// What works for a banner's session right now (CLAUDE.md rule 3). Built
/// from the session in the latest snapshot; an unknown session gets nothing.
public struct BannerCapability: Sendable, Equatable {
    public var canJump: Bool
    public var canAttach: Bool

    public init(canJump: Bool = false, canAttach: Bool = false) {
        self.canJump = canJump
        self.canAttach = canAttach
    }

    public init(session: Session?) {
        canJump = session?.capabilities.jump != nil
        canAttach = session?.attachCommand != nil
    }
}

/// The categories the app registers. The agent names the first four; the app
/// swaps in a variant without Jump when Jump can't work for that session.
public enum BannerCategoryID: String, CaseIterable, Sendable, Equatable {
    case session = "WK_SESSION"
    case sessionAttach = "WK_SESSION_ATTACH"
    case sessionMute = "WK_SESSION_MUTE"
    case permission = "WK_PERMISSION"
    case finished = "WK_FINISHED"
    case finishedNoJump = "WK_FINISHED_NOJUMP"
    case info = "WK_INFO"

    /// Before M9 no category offers Reply, Allow once or Deny.
    public var actions: [(id: BannerActionID, title: String)] {
        switch self {
        case .session:
            [(.jump, "Jump"), (.mute, "Mute")]
        case .sessionAttach:
            [(.copyAttach, "Copy attach command"), (.mute, "Mute")]
        case .sessionMute:
            [(.mute, "Mute")]
        case .permission:
            [(.show, "Show")]
        case .finished:
            [(.jump, "Jump"), (.logbook, "Logbook")]
        case .finishedNoJump:
            [(.logbook, "Logbook")]
        case .info:
            []
        }
    }

    /// The category to show for the agent's `category`, given what works.
    /// An unknown category gets no buttons.
    public static func resolve(_ agentCategory: String, _ cap: BannerCapability) -> BannerCategoryID {
        switch BannerCategoryID(rawValue: agentCategory) {
        case .session?:
            cap.canJump ? .session : (cap.canAttach ? .sessionAttach : .sessionMute)
        case .finished?:
            cap.canJump ? .finished : .finishedNoJump
        case .permission?:
            .permission
        default:
            .info
        }
    }
}

/// Where a click on a banner, or one of its buttons, goes.
public enum BannerRoute: Sendable, Equatable {
    case jump(sid: String)
    case copyAttach(sid: String)
    case mute(sid: String)
    case detail(sid: String)
    case logbook
    case sessions
    case none
}

public enum BannerRouter {
    /// `actionID` is nil for a click on the banner body. The capability is
    /// read again at click time, so a button that stopped working opens the
    /// session in the panel instead.
    public static func route(actionID: String?, sid: String?, capability: BannerCapability) -> BannerRoute {
        guard let actionID else {
            guard let sid else { return .sessions }
            return capability.canJump ? .jump(sid: sid) : .detail(sid: sid)
        }
        switch BannerActionID(rawValue: actionID) {
        case .jump?:
            guard let sid else { return .sessions }
            return capability.canJump ? .jump(sid: sid) : .detail(sid: sid)
        case .copyAttach?:
            guard let sid else { return .sessions }
            return capability.canAttach ? .copyAttach(sid: sid) : .detail(sid: sid)
        case .mute?:
            return sid.map { .mute(sid: $0) } ?? .none
        case .show?:
            return sid.map { .detail(sid: $0) } ?? .sessions
        case .logbook?:
            return .logbook
        case nil:
            return .none
        }
    }
}

/// A banner Notification Center still shows.
public struct DeliveredBanner: Sendable, Equatable {
    public let id: String
    public let sid: String?
    public let category: String

    public init(id: String, sid: String?, category: String) {
        self.id = id
        self.sid = sid
        self.category = category
    }
}

public enum BannerReconciler {
    /// Banners of sessions that no longer wait, for example answered while
    /// the agent or the app was not running. Finished and info banners stay,
    /// and so do banners of sessions the snapshot doesn't know.
    public static func stale(delivered: [DeliveredBanner], sessions: [Session]) -> [String] {
        let waitingFamily: Set<BannerCategoryID> = [.session, .sessionAttach, .sessionMute, .permission]
        return delivered.compactMap { d in
            guard let cat = BannerCategoryID(rawValue: d.category), waitingFamily.contains(cat),
                  let sid = d.sid,
                  let session = sessions.first(where: { $0.sid == sid }) else {
                return nil
            }
            return session.group == 1 ? nil : d.id
        }
    }
}

extension BannerPayload {
    /// True once the agent has stopped waiting for this banner's ack and sent
    /// its own fallback: showing it now would deliver it twice.
    public func isExpired(nowMs: Int64) -> Bool {
        deadlineMs.map { nowMs > $0 } ?? false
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

    public static func from(
        payload: BannerPayload,
        isDark: Bool = false,
        capability: BannerCapability = BannerCapability()
    ) -> BannerContentSpec {
        let cat = BannerCategoryID.resolve(payload.category, capability)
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
            drawCheckmark(in: glyphRect, color: fg)
        }

        NSGraphicsContext.restoreGraphicsState()
        return rep.representation(using: .png, properties: [:])
    }

    /// The done tile's check, on a 12-unit grid.
    private static func drawCheckmark(in rect: CGRect, color: NSColor) {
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

    /// Bump when the tile drawing changes without a new app version.
    static let drawingVersion = 1

    /// `$TMPDIR/watchkeeper-tiles-<uid>-<app version>-d<drawing>`: an upgrade
    /// gets a fresh folder, so it never shows tiles an older build drew.
    public static var defaultCacheDirectory: URL {
        let app = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "dev"
        let safe = app.filter { $0.isLetter || $0.isNumber || $0 == "." }
        return FileManager.default.temporaryDirectory.appendingPathComponent(
            "watchkeeper-tiles-\(getuid())-\(safe.isEmpty ? "dev" : safe)-d\(drawingVersion)",
            isDirectory: true
        )
    }

    public static func cachedTileURL(kind: StateTileKind, in dir: URL = defaultCacheDirectory) -> URL? {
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
