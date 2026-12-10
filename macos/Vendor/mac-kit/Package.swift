// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MacKit",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "MacKit", targets: ["MacKit"]),
        // The guard scanner, for an app's own tests that check single files against one rule.
        .library(name: "MacKitGuards", targets: ["MacKitGuards"]),
    ],
    targets: [
        // The house UI kit. It imports only SwiftUI, AppKit, QuartzCore and Foundation (the purity guard).
        // The folder is named Kit because the guards give files under a `Kit` path component the kit's
        // allowances.
        .target(name: "MacKit", path: "Sources/Kit"),
        .target(name: "MacKitGuards", path: "Sources/KitGuards"),
        .testTarget(name: "MacKitTests", dependencies: ["MacKit", "MacKitGuards"]),
    ]
)
