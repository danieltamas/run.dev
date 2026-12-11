import Foundation
import XCTest
import Darwin

struct AppJob {
    let process: Process
    let out: URL
    let err: URL
}

struct AcceptanceFailure: Error, CustomStringConvertible {
    let description: String
    init(_ text: String) { description = text }
}

func require(_ condition: @autoclosure () -> Bool, _ message: String) throws {
    if !condition() { throw AcceptanceFailure(message) }
}

final class AppLab {
    let repo: URL
    let root: URL
    var environment: [String: String]
    private var processes: [Process] = []
    private var serial = 0

    init() throws {
        var candidate = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        while !FileManager.default.fileExists(atPath: candidate.appendingPathComponent("docs/PROTOCOL.md").path) {
            let parent = candidate.deletingLastPathComponent()
            try require(parent != candidate, "repository root not found")
            candidate = parent
        }
        repo = candidate
        root = URL(fileURLWithPath: "/tmp/rd-swift-" + UUID().uuidString)
        for part in ["home", "run", "renders"] {
            try FileManager.default.createDirectory(at: root.appendingPathComponent(part), withIntermediateDirectories: true)
        }
        environment = ["HOME": root.appendingPathComponent("home").path,
                       "RUNDEV_HOME": root.appendingPathComponent("run").path,
                       "RUNDEV_NO_SYSTEM": "1", "RUNDEV_HTTP_PORT": "0", "RUNDEV_HTTPS_PORT": "0",
                       "RUNDEV_AUTOSTART": "0", "RUNDEV_TEST_HOOKS": "1", "PATH": "/usr/bin:/bin"]
        do {
            let contract = try run("rundev", ["contract"])
            let expected = try JSONSerialization.jsonObject(with: Data("{\"protocol\":{\"major\":1,\"minor\":0},\"test_contract\":1}".utf8)) as! NSDictionary
            let actualBytes = try JSONSerialization.data(withJSONObject: contract, options: [.sortedKeys])
            let expectedBytes = try JSONSerialization.data(withJSONObject: expected, options: [.sortedKeys])
            try require(actualBytes == expectedBytes, "unsafe rundev: exact test contract JSON required")
        } catch { cleanup(); throw error }
    }

    func binary(_ name: String) throws -> URL {
        let paths = ["rundev": ("RUNDEV_BIN", "target/debug/rundev"),
                     "rundev-probe": ("RUNDEV_PROBE_BIN", "target/debug/rundev-probe"),
                     "RunDev": ("RUNDEV_APP_BIN", "macos/.build/debug/RunDev")]
        let pair = paths[name]!
        let value = ProcessInfo.processInfo.environment[pair.0] ?? pair.1
        let url = value.hasPrefix("/") ? URL(fileURLWithPath: value) : repo.appendingPathComponent(value)
        try require(FileManager.default.isExecutableFile(atPath: url.path), "\(name) not built: \(url.path)")
        return url
    }

    func run(_ name: String, _ arguments: [String], json: Bool = true) throws -> NSDictionary {
        try finish(launch(binary(name), arguments), json: json)
    }

    func launch(_ executable: URL, _ arguments: [String]) throws -> AppJob {
        serial += 1
        let out = root.appendingPathComponent("stdout-\(serial)")
        let err = root.appendingPathComponent("stderr-\(serial)")
        FileManager.default.createFile(atPath: out.path, contents: nil)
        FileManager.default.createFile(atPath: err.path, contents: nil)
        let output = try FileHandle(forWritingTo: out)
        let errors = try FileHandle(forWritingTo: err)
        defer { try? output.close(); try? errors.close() }
        let process = Process()
        // exec preserves the PID after creating an isolated process group for cleanup.
        process.executableURL = URL(fileURLWithPath: "/usr/bin/perl")
        process.arguments = ["-e", "setpgrp(0,0) or die $!; exec @ARGV; die $!", executable.path] + arguments
        process.environment = environment
        process.currentDirectoryURL = root
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = output
        process.standardError = errors
        try process.run()
        processes.append(process)
        return AppJob(process: process, out: out, err: err)
    }

    func finish(_ job: AppJob, json: Bool = true) throws -> NSDictionary {
        let process = job.process
        // clock-wait: bounded binary completion, including a replay waiting on a fixture barrier.
        let deadline = Date().addingTimeInterval(10)
        while process.isRunning && Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        if process.isRunning { terminate(process); throw AcceptanceFailure("binary timed out after 10 s") }
        let stderr = String(decoding: try Data(contentsOf: job.err), as: UTF8.self)
        try require(process.terminationStatus == 0, "binary failed: \(stderr)")
        if !json { return [:] }
        let value = try JSONSerialization.jsonObject(with: Data(contentsOf: job.out))
        guard let object = value as? NSDictionary else { throw AcceptanceFailure("expected one JSON object") }
        return object
    }

    private func signal(_ process: Process, _ value: String) {
        let kill = Process()
        kill.executableURL = URL(fileURLWithPath: "/bin/kill")
        kill.arguments = [value, "--", "-\(process.processIdentifier)"]
        kill.environment = environment
        kill.standardOutput = FileHandle.nullDevice
        kill.standardError = FileHandle.nullDevice
        try? kill.run()
        let deadline = Date().addingTimeInterval(1)
        while kill.isRunning && Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        if kill.isRunning { kill.terminate() }
    }

    private func terminate(_ process: Process) {
        // A renderer's leader may have exited while one of its children remains.
        signal(process, "-TERM")
        let deadline = Date().addingTimeInterval(0.1)
        while process.isRunning && Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        signal(process, "-KILL")
    }
    private func cleanup() {
        for process in processes.reversed() { terminate(process) }
        // The slow deploy fixture records its own process-group leader outside the git worktree.
        if let text = try? String(contentsOf: root.appendingPathComponent("deploy.pid"), encoding: .utf8),
           let pid = Int32(text.trimmingCharacters(in: .whitespacesAndNewlines)), pid > 1 {
            Darwin.kill(-pid, SIGKILL)
            Darwin.kill(pid, SIGKILL)
        }
        try? FileManager.default.removeItem(at: root)
    }
    deinit { cleanup() }

    func poll(_ condition: () throws -> Bool) throws {
        // clock-wait: bounded observation of socket/file state, never a fixed settling delay.
        let deadline = Date().addingTimeInterval(10)
        while try !condition() {
            try require(Date() < deadline, "condition not met within 10 s")
            Thread.sleep(forTimeInterval: 0.01)
        }
    }

    func writeJSON(_ value: Any, to path: URL) throws {
        try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]).write(to: path, options: .atomic)
    }

    func seedProject() throws -> URL {
        let work = root.appendingPathComponent("work")
        let projects = root.appendingPathComponent("run/projects")
        for dir in [work, projects, root.appendingPathComponent("tools")] {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        environment["RUNDEV_TOOL_DIRS"] = root.appendingPathComponent("tools").path
        environment["RUNDEV_ACTION_LOG"] = root.appendingPathComponent("actions.jsonl").path
        let socket = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        try require(socket >= 0, "cannot reserve fixture port")
        defer { Darwin.close(socket) }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        var size = socklen_t(MemoryLayout<sockaddr_in>.size)
        try withUnsafeMutablePointer(to: &address) { pointer in
            try pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                try require(Darwin.bind(socket, $0, size) == 0, "cannot bind fixture port")
                try require(getsockname(socket, $0, &size) == 0, "cannot read fixture port")
            }
        }
        let port = UInt16(bigEndian: address.sin_port)
        try require(port > 0 && port != 1111 && port != 1112, "unsafe fixture port")
        let config: [String: Any] = ["name": "harbor", "domain": "harbor.local", "services": ["api": [
            "path": work.path, "command": "/usr/bin/true", "port": Int(port), "subdomain": "api", "env": [:]]]]
        let path = projects.appendingPathComponent("harbor.yaml")
        try writeJSON(config, to: path) // JSON is a YAML subset; no parser dependency is needed.
        return path
    }

    func daemon() throws {
        let job = try launch(binary("rundev"), ["daemon"])
        try poll {
            try require(job.process.isRunning, "daemon exited before creating its socket")
            return FileManager.default.fileExists(atPath: root.appendingPathComponent("run/rundev.sock").path)
        }
        let hello = try run("rundev-probe", ["hello"])
        try require(hello["type"] as? String == "hello", "daemon hello missing")
    }

    func snapshot() throws -> NSDictionary {
        try run("rundev-probe", ["request", "{\"type\":\"get_snapshot\"}"])
    }

    func actions() throws -> [[String: Any]] {
        let path = root.appendingPathComponent("actions.jsonl")
        guard FileManager.default.fileExists(atPath: path.path) else { return [] }
        return try String(contentsOf: path, encoding: .utf8).split(separator: "\n").map {
            guard let action = try JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] else {
                throw AcceptanceFailure("invalid action log record")
            }
            return action
        }
    }

    func replay(_ steps: [[String: Any]]) throws -> AppJob {
        let path = root.appendingPathComponent("replay-\(UUID().uuidString).json")
        try writeJSON(["steps": steps], to: path)
        return try launch(binary("RunDev"), ["--replay", path.path])
    }

    func slowDeploy() throws -> URL {
        let configPath = try seedProject()
        let work = root.appendingPathComponent("work")
        let fifo = root.appendingPathComponent("release.fifo")
        try require(mkfifo(fifo.path, 0o600) == 0, "cannot create deploy release FIFO")
        let started = root.appendingPathComponent("step-started")
        let script = work.appendingPathComponent("step.sh")
        try "#!/bin/sh\necho $$ > '\(root.path)/deploy.pid'\necho started >> '\(started.path)'\nread release < '\(fifo.path)'\n"
            .write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        func git(_ args: [String]) throws {
            _ = try finish(launch(URL(fileURLWithPath: "/usr/bin/git"),
                ["-C", work.path, "-c", "user.name=Acceptance", "-c", "user.email=acceptance@example.invalid",
                 "-c", "commit.gpgsign=false", "-c", "protocol.file.allow=always"] + args), json: false)
        }
        try git(["init", "-b", "main"])
        try git(["add", "."])
        try git(["commit", "-m", "fixture"])
        let remote = root.appendingPathComponent("remote.git").path
        try git(["init", "--bare", remote])
        try git(["remote", "add", "origin", remote])
        try git(["push", "-u", "origin", "main"])
        var config = try JSONSerialization.jsonObject(with: Data(contentsOf: configPath)) as! [String: Any]
        var services = try XCTUnwrap(config["services"] as? [String: [String: Any]])
        var service = try XCTUnwrap(services["api"])
        // clock-wait: the step blocks on a FIFO through all replay presses; timeout bounds failure cleanup.
        service["deploy"] = ["branch": "main", "env": "none", "steps": [["argv": ["./step.sh"], "timeout_s": 30]]]
        services["api"] = service
        config["services"] = services
        try writeJSON(config, to: configPath)
        return started
    }

    func renders(stress: Bool = false) throws -> [[String: Any]] {
        let dir = root.appendingPathComponent("renders")
        var args = ["--render-screenshots", dir.path, "--all-looks"]
        if stress { args.append("--stress") }
        _ = try run("RunDev", args, json: false)
        let manifest = try JSONSerialization.jsonObject(with: Data(contentsOf: dir.appendingPathComponent("manifest.json"))) as? [String: Any]
        try require(manifest?["scale"] as? Int == 2, "render manifest scale must be 2")
        guard let renders = manifest?["renders"] as? [[String: Any]], !renders.isEmpty else {
            throw AcceptanceFailure("render manifest has no renders")
        }
        for render in renders {
            guard let file = render["file"] as? String else { throw AcceptanceFailure("render missing file") }
            let path = dir.appendingPathComponent(file).standardizedFileURL
            try require(path.path.hasPrefix(dir.path + "/"), "render file escapes output directory")
            let bytes = [UInt8](try Data(contentsOf: path))
            try require(bytes.count > 24 && Array(bytes.prefix(8)) == [137,80,78,71,13,10,26,10], "missing or invalid PNG: \(file)")
            func dimension(_ start: Int) -> Int { bytes[start..<start+4].reduce(0) { ($0 << 8) | Int($1) } }
            let width = try number(render, "width_pt")
            let height = try number(render, "height_pt")
            try require(Double(dimension(16)) == width * 2 && Double(dimension(20)) == height * 2, "PNG dimensions disagree with manifest: \(file)")
        }
        return renders
    }
}

func number(_ object: [String: Any], _ key: String) throws -> Double {
    guard let value = object[key] as? NSNumber else { throw AcceptanceFailure("missing number \(key)") }
    return value.doubleValue
}

let looks = ["rundev", "solidGlass", "solidGlassLight"]
let tabs = ["services", "domains", "deploys", "logs"]
let panes = ["general", "projects", "deploy", "proxy", "cloak", "notifications", "agent-access", "more-apps", "about"]
let sheets = ["sheet-new-project", "sheet-new-service", "sheet-deploy", "sheet-new-project-stale"]

func render(_ renders: [[String: Any]], _ look: String, _ screen: String) throws -> [String: Any] {
    let found = renders.filter { $0["look"] as? String == look && $0["screen"] as? String == screen }
    try require(found.count == 1, "expected exactly one \(look)/\(screen), got \(found.count)")
    return found[0]
}
