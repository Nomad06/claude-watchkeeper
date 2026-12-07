import AppKit

public extension PanelKey {
    /// Maps a key press in the panel to a `PanelKey`. While a text field has focus (logbook
    /// search), only esc and the ⌘ shortcuts are taken; every other key types.
    static func from(keyCode: UInt16, modifiers: NSEvent.ModifierFlags, characters: String?, typing: Bool) -> PanelKey? {
        let mods = modifiers.intersection([.command, .option, .control, .shift])
        if mods == .command {
            switch characters?.lowercased() {
            case "1": return .sessionsTab
            case "2": return .logbookTab
            case "f": return .search
            case ",": return .settings
            default: return nil
            }
        }
        if keyCode == 53 { return .escape }
        guard !typing, mods.isEmpty else { return nil }
        switch keyCode {
        case 126: return .up
        case 125: return .down
        case 123: return .left
        case 124: return .right
        case 36, 76: return .enter
        case 49: return .space
        default: return nil
        }
    }
}
