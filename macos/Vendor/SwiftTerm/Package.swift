// swift-tools-version:6.0
// SwiftTerm v1.21.0 (MIT, github.com/migueldeicaza/SwiftTerm, commit 222bb3b8dfeeb64ebc37873f5564e5fd241fcbb5),
// the library sources only. Vendored 2026-12-12 after the inspection sandbox (its one FAIL was a browser test
// outside Sources; the owner released the library). Never edit the copy: re-vendor a newer tag instead.
// The Metal shader is left out (RunDev draws with the default CoreGraphics renderer), and the build-info plugin
// is replaced by BuildInfo.swift.
import PackageDescription

let package = Package(
    name: "SwiftTerm",
    platforms: [.macOS(.v14)],
    products: [.library(name: "SwiftTerm", targets: ["SwiftTerm"])],
    targets: [
        .target(name: "SwiftTerm", path: "Sources/SwiftTermLib",
                exclude: ["Mac/README.md", "Apple/Metal/Shaders.metal"]),
    ],
    // Upstream builds in the Swift 5 language mode; Swift 6 strict concurrency rejects its global caches.
    swiftLanguageModes: [.v5]
)
