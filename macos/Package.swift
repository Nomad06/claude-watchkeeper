// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Watchkeeper",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "WatchkeeperCore", targets: ["WatchkeeperCore"]),
        .executable(name: "Watchkeeper", targets: ["Watchkeeper"]),
    ],
    targets: [
        .target(
            name: "WatchkeeperCore",
            path: "Sources/WatchkeeperCore"
        ),
        .executableTarget(
            name: "Watchkeeper",
            dependencies: ["WatchkeeperCore"],
            path: "Sources/Watchkeeper"
        ),
        // The M4 memory baseline (see measure-rss.sh), not shipped: an empty status-item app
        // with no SwiftUI, and the same app with one SwiftUI panel.
        .executableTarget(
            name: "WatchkeeperBaseline",
            path: "Sources/WatchkeeperBaseline"
        ),
        .executableTarget(
            name: "WatchkeeperBaselinePanel",
            path: "Sources/WatchkeeperBaselinePanel"
        ),
        .testTarget(
            name: "WatchkeeperTests",
            dependencies: ["WatchkeeperCore"],
            path: "Tests/WatchkeeperTests",
            exclude: ["Goldens", "Fixtures"]
        ),
    ]
)
