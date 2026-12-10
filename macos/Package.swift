// swift-tools-version:6.0
// RunDev.app (docs/PLAN.md U8). The acceptance test targets import only XCTest and Foundation and
// drive the built RunDev binary (docs/PROTOCOL.md "Test contract"). RunDevCore holds the protocol
// types shared by the app; RunDev is the app executable.
import PackageDescription

let package = Package(
    name: "RunDev",
    platforms: [.macOS(.v14)],
    // The house UI kit, copied from mac-kit (the source of truth) by scripts/sync-kit.sh. Never edit the copy.
    dependencies: [.package(path: "Vendor/mac-kit")],
    targets: [
        .target(name: "RunDevCore", path: "Sources/RunDevCore"),
        .executableTarget(name: "RunDev", dependencies: ["RunDevCore", .product(name: "MacKit", package: "mac-kit")],
                          path: "Sources/RunDev"),
        .testTarget(name: "U8Tests", path: "Tests/U8Tests"),
        .testTarget(name: "U9Tests", path: "Tests/U9Tests"),
        .testTarget(name: "U10Tests", path: "Tests/U10Tests"),
    ]
)
