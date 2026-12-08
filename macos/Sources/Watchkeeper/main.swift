import AppKit
import ServiceManagement

// `--unregister-login-item`: used by `install.sh --uninstall` to remove the "Start at login"
// item before the app is deleted. No menu bar item, no agent, no window.
if CommandLine.arguments.contains("--unregister-login-item") {
    if SMAppService.mainApp.status == .enabled {
        try? SMAppService.mainApp.unregister()
    }
    exit(0)
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let delegate = AppDelegate()
    app.delegate = delegate
    withExtendedLifetime(delegate) {
        app.run()
    }
}
