// RunDev.app entry: the test and tool seams (docs/PROTOCOL.md "Test contract"), else the menu bar app.
import AppKit
import Foundation
import RunDevCore

let arguments = CommandLine.arguments

/// `RunDev --protocol-roundtrip <fixture>`: decode into the RunDevCore types, print the re-encoded JSON.
/// The direction comes from the fixture name (`client.*` or `daemon.*`).
func protocolRoundtrip(_ path: String) -> Int32 {
    let url = URL(fileURLWithPath: path)
    do {
        let data = try Data(contentsOf: url)
        let fromDaemon = !url.lastPathComponent.hasPrefix("client.")
        let encoded = try ProtocolCodec.roundtrip(data, fromDaemon: fromDaemon)
        FileHandle.standardOutput.write(encoded)
        FileHandle.standardOutput.write(Data("\n".utf8))
        return 0
    } catch {
        FileHandle.standardError.write(Data("roundtrip: \(path): \(error)\n".utf8))
        return 1
    }
}

func value(after flag: String) -> String? {
    guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else { return nil }
    return arguments[index + 1]
}

if let fixture = value(after: "--protocol-roundtrip") {
    exit(protocolRoundtrip(fixture))
}

if arguments.contains("--about-json") {
    let data = MainActor.assumeIsolated { (try? JSONSerialization.data(withJSONObject: AboutModel().json, options: [.sortedKeys])) ?? Data() }
    FileHandle.standardOutput.write(data + Data("\n".utf8))
    exit(0)
}

if let directory = value(after: "--render-screenshots") {
    do {
        try MainActor.assumeIsolated {
            let url = URL(fileURLWithPath: directory)
            if let look = value(after: "--look") {
                try RenderCommand.runPart(directory: url, look: look, slice: Int(value(after: "--slice") ?? "0") ?? 0,
                                           stress: arguments.contains("--stress"))
            } else {
                try RenderCommand.run(directory: url, allLooks: arguments.contains("--all-looks"), stress: arguments.contains("--stress"))
            }
        }
        exit(0)
    } catch {
        FileHandle.standardError.write(Data("render: \(error)\n".utf8))
        exit(1)
    }
}

if let path = value(after: "--render-icon") {
    do {
        try MainActor.assumeIsolated {
            _ = NSApplication.shared
            try IconRender.write(to: path, pixels: Int(value(after: path) ?? "1024") ?? 1024, glyph: arguments.contains("--glyph"))
        }
        exit(0)
    } catch {
        FileHandle.standardError.write(Data("icon: \(error)\n".utf8))
        exit(1)
    }
}

// `--handle-url <url>`: what a click on the link would show, as JSON. Never contacts the daemon.
if let raw = value(after: "--handle-url") {
    guard let url = URL(string: raw), let link = MainActor.assumeIsolated({ Link(url) }) else {
        FileHandle.standardError.write(Data("not a rundev navigation link: \(raw)\n".utf8))
        exit(1)
    }
    let json = MainActor.assumeIsolated { link.json }
    FileHandle.standardOutput.write((try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys])) ?? Data())
    FileHandle.standardOutput.write(Data("\n".utf8))
    exit(0)
}

if let path = value(after: "--replay") {
    Task { @MainActor in exit(await ReplayCommand.run(path)) }
    RunLoop.main.run()
}

RunDevApp.main()
