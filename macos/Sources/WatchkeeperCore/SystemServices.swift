import AppKit
import Foundation

/// The clipboard, behind a protocol so tests never touch the real one.
@MainActor
public protocol Pasteboard: AnyObject {
    func copy(_ text: String)
}

/// The few things the app asks of macOS, behind a protocol so tests never open anything.
@MainActor
public protocol SystemActions: AnyObject {
    /// Opens a file in its default app. False when it couldn't.
    func openFile(_ url: URL) -> Bool
    func revealInFinder(_ path: String)
    /// Opens the terminal app that `program` (`TERM_PROGRAM`) names, else Terminal. False when
    /// neither is installed.
    func openTerminal(program: String?) -> Bool
}

public final class SystemPasteboard: Pasteboard {
    public init() {}

    public func copy(_ text: String) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setString(text, forType: .string)
    }
}

public final class SystemWorkspace: SystemActions {
    public init() {}

    public func openFile(_ url: URL) -> Bool {
        NSWorkspace.shared.open(url)
    }

    public func revealInFinder(_ path: String) {
        guard !path.isEmpty else { return }
        NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: path)
    }

    public func openTerminal(program: String?) -> Bool {
        let ws = NSWorkspace.shared
        guard let url = ws.urlForApplication(withBundleIdentifier: TerminalApps.bundleID(for: program))
            ?? ws.urlForApplication(withBundleIdentifier: TerminalApps.fallback)
        else { return false }
        let config = NSWorkspace.OpenConfiguration()
        config.activates = true
        ws.openApplication(at: url, configuration: config)
        return true
    }
}

/// `TERM_PROGRAM` values to app bundle ids, for "Open in Terminal".
public enum TerminalApps {
    public static let fallback = "com.apple.Terminal"

    public static func bundleID(for program: String?) -> String {
        switch program?.lowercased() {
        case "iterm.app", "iterm2": "com.googlecode.iterm2"
        case "wezterm": "com.github.wez.wezterm"
        case "kitty": "net.kovidgoyal.kitty"
        case "ghostty": "com.mitchellh.ghostty"
        case "warpterminal", "warp": "dev.warp.Warp-Stable"
        default: fallback
        }
    }
}
