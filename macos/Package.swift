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
        // The M4 memory baseline: an empty status-item app (see measure-rss.sh). Not shipped.
        .executableTarget(
            name: "WatchkeeperBaseline",
            path: "Sources/WatchkeeperBaseline"
        ),
        .testTarget(
            name: "WatchkeeperTests",
            dependencies: ["WatchkeeperCore"],
            path: "Tests/WatchkeeperTests",
            exclude: ["Goldens"]
        ),
    ]
)
