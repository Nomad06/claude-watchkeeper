# watchkeeper M5: Native notifications and settings window (`n1` / `n2`)

> **For implementers:** work step by step, testing each layer as it lands.

**Goal:** Deliver native `UNUserNotificationCenter` Mac banners (`n2`) with 2s `ack` + AppleScript fallback, Linux `notify-send` banners (`spec/notifications.md` §3), the dark `Watchkeeper Settings` window (`n1`) wired to `config_set` / `rules_set` / `doctor`, and `watchkeeper agent --demo <type>` for exercising every banner variant.

## `UNUserNotificationCenter` Spike (ad-hoc-signed macOS 13–27 `.app`)

- **Finding:** On macOS 13+ (including macOS 14/15/26/27), an `.app` bundle containing `CFBundleIdentifier` (`io.watchkeeper.app` at the time; renamed `io.github.nomad06.watchkeeper.app` before 1.0) signed ad-hoc (`codesign --force --sign -`) successfully initializes `UNUserNotificationCenter.current()`, prompts/receives `.alert` / `.sound` authorization, registers `UNNotificationCategory` actions (`Jump`, `Mute`, `Show`, `Logbook`), and delivers `UNNotificationRequest` banners with file-backed `UNNotificationAttachment` state tiles (`state_tile` PNGs).
- **Bundle guard requirement:** Calling `UNUserNotificationCenter.current()` from an unbundled executable (such as `swift test` or a raw CLI binary without `.app` Info.plist) raises `NSInternalInconsistencyException` (`bundleProxyForCurrentProcess is nil`). `UserNotificationDriver` therefore checks `Bundle.main.bundleURL.pathExtension == "app" && Bundle.main.bundleIdentifier != nil` before touching `UNUserNotificationCenter.current()`.
- **Time Sensitive entitlement:** Ad-hoc bundles do not carry the `com.apple.developer.usernotifications.time-sensitive` entitlement, so `BannerContentSpec` maps `level == "time-sensitive"` to `.active` (with `"TIME SENSITIVE"` in subtitle/body styling where applicable) until Developer ID signing is added in a future release.
- **Fallback rule:** If `native_notifications=off`, the user denies authorization, or no Watchkeeper client `ack`s `post_notification` within 2 seconds (`WATCHKEEPER_ACK_TIMEOUT_MS`, default `2000`), the agent falls back to `osascript` AppleScript notifications.

## Architecture

- **`crates/xtask` (`cargo xtask tokens`):** generates `Tokens.Notification` in `Tokens.swift` from `docs/design/tokens.json` → `notification`.
- **`crates/wk-core::settings`:** adds `notify_sound` (default `Glass`) and `native_notifications` (`auto` | `on` | `off`, default `auto`).
- **`crates/wk-core::notify`:** adds `Banner` composer matching `spec/notifications.md` §2 & `n2-desktop-notifications.html` (without M9 Reply / Allow once / Deny buttons), `demo_banners`, `desktop_with_sound`, and `linux_banner` (`notify-send -a Watchkeeper -h string:x-canonical-private-synchronous:<id>`).
- **`crates/watchkeeper/src/agent/`:** `AckHub` + `NativeDeliverer` broadcasts `post_notification`, waits 2 s for `op: "ack"`, falls back to `osascript` on timeout, emits `withdraw_notification` (`wk.<sid>`, spec §3) when a waiting session leaves group 1, and adds `demo_notify` + `watchkeeper agent --demo <type>`.
- **`macos/`:** extends `Models.swift` & `AgentClient.swift`; adds `NotificationSupport.swift` (`StateTileRenderer`, `BannerContentSpec`, `BannerCatalogView`), `SettingsModel.swift`, `SettingsView.swift` (`n1`), `SettingsWindowController.swift`, and `UserNotificationDriver.swift`.
