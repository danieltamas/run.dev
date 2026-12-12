import Foundation
import Observation
import RunDevCore

/// What the shell window shows about the URL's repo, read with `git` every few seconds while the window is open.
struct GitState: Equatable {
    var branch = ""
    var head = ""
    var subject = ""
    var when = ""
    /// `git status --porcelain` lines: every file `git add -A` would take.
    var changes: [String] = []
    var ahead = 0
    var behind = 0
    var upstream = false
    var problem: String?

    var onMain: Bool { branch == "main" || branch == "master" }
}

/// One variable of the service env, as `rundev env --json` lists it.
struct EnvVar: Identifiable, Decodable, Equatable {
    let name: String
    /// `dotenv`, `yaml` or `cloak`: the source whose value wins.
    let source: String
    let value: String?
    var id: String { name }
}

/// The whole `rundev env --json` answer.
struct EnvListing: Decodable, Equatable {
    let cloak: Bool
    let cloakError: String?
    let vars: [EnvVar]

    enum CodingKeys: String, CodingKey { case cloak, cloakError = "cloak_error", vars }
}

/// One shell window's state: the repo it reads and the two writes it offers, Commit all and Push.
/// Both run `/usr/bin/git` in this process on the owner's press, never as a daemon action (SECURITY.md row 11).
@MainActor
@Observable
final class ShellModel {
    let serviceID: String
    let path: String
    var git = GitState()
    var message = ""
    /// The first Commit press lists the files; the second commits them.
    var commitArmed = false
    var working = false
    var note: (text: String, ok: Bool)?
    /// Bumped to start a new shell in the same window.
    var shellRun = 0
    var shellExited = false
    /// A `.cloak` marker in the folder or above it: the service env includes the vault's secrets.
    var cloakVault: Bool
    /// Loaded only on the owner's press: reading a Cloak vault asks for Touch ID. Kept in memory, never written.
    var env: EnvListing?
    var envLoading = false
    var envError: String?
    /// The names whose values are shown; every other value stays masked.
    var revealed: Set<String> = []
    @ObservationIgnored var terminate: (() -> Void)?
    @ObservationIgnored private var poll: Task<Void, Never>?

    init(serviceID: String, path: String) {
        self.serviceID = serviceID
        self.path = path
        cloakVault = Self.hasCloakVault(path)
    }

    func loadEnv() {
        guard !envLoading else { return }
        envLoading = true
        envError = nil
        Task { [serviceID] in
            let result = await Task.detached { Self.readEnv(serviceID) }.value
            envLoading = false
            revealed = []
            switch result {
            case .success(let listing): env = listing
            case .failure(let error): envError = error.description
            }
        }
    }

    func hideEnv() {
        env = nil
        revealed = []
    }

    func toggleReveal(_ name: String) {
        if revealed.contains(name) { revealed.remove(name) } else { revealed.insert(name) }
    }

    nonisolated static func hasCloakVault(_ path: String) -> Bool {
        guard !path.isEmpty else { return false }
        var dir = URL(fileURLWithPath: path)
        while true {
            if FileManager.default.fileExists(atPath: dir.appendingPathComponent(".cloak").path) { return true }
            let parent = dir.deletingLastPathComponent()
            if parent.path == dir.path { return false }
            dir = parent
        }
    }

    /// `rundev env <url> --values --json`, run as the owner like `rundev shell`: the values never cross the daemon socket.
    nonisolated static func readEnv(_ target: String) -> Result<EnvListing, DaemonError> {
        let process = Process()
        do { process.executableURL = URL(fileURLWithPath: try DaemonLauncher.binary()) } catch let error as DaemonError {
            return .failure(error)
        } catch { return .failure(DaemonError(error.localizedDescription)) }
        process.arguments = ["env", target, "--values", "--json"]
        let out = Pipe()
        let err = Pipe()
        process.standardOutput = out
        process.standardError = err
        process.standardInput = FileHandle.nullDevice
        do { try process.run() } catch { return .failure(DaemonError(error.localizedDescription)) }
        let data = out.fileHandleForReading.readDataToEndOfFile()
        let errors = err.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0, let listing = try? JSONDecoder().decode(EnvListing.self, from: data) else {
            let text = String(decoding: errors, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            return .failure(DaemonError(text.isEmpty ? "rundev env failed" : text))
        }
        return .success(listing)
    }

    func start() {
        poll?.cancel()
        poll = Task { [path] in
            while !Task.isCancelled {
                let state = await Task.detached { Self.read(path) }.value
                if self.git != state { self.git = state }
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    func stop() {
        poll?.cancel()
        terminate?()
    }

    func restartShell() {
        terminate?()
        shellExited = false
        shellRun += 1
    }

    var commitBlocker: String? {
        if git.problem != nil { return "Not a git repository" }
        if !git.onMain { return "On \(git.branch.isEmpty ? "a detached HEAD" : git.branch), not main" }
        if git.changes.isEmpty { return "Nothing to commit" }
        return nil
    }

    func commitPress() {
        guard commitBlocker == nil, !working else { return }
        let text = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { note = ("Write a commit message first.", false); return }
        if !commitArmed { commitArmed = true; note = nil; return }
        commitArmed = false
        working = true
        Task { [path] in
            let result = await Task.detached { () -> (String, Bool) in
                if let error = Self.git(path, ["add", "-A"]).error { return (error, false) }
                let commit = Self.git(path, ["commit", "-m", text])
                if let error = commit.error { return (error, false) }
                return ("Committed: \(Self.git(path, ["log", "-1", "--format=%h %s"]).output)", true)
            }.value
            working = false
            note = result
            if result.1 { message = "" }
            git = await Task.detached { Self.read(path) }.value
        }
    }

    func cancelCommit() { commitArmed = false }

    func push() {
        guard !working else { return }
        working = true
        Task { [path] in
            let run = await Task.detached { Self.git(path, ["push", "origin", "HEAD"]) }.value
            working = false
            note = run.error.map { ($0, false) } ?? ("Pushed \(git.branch) to origin.", true)
            git = await Task.detached { Self.read(path) }.value
        }
    }

    // MARK: git

    nonisolated static func read(_ path: String) -> GitState {
        var state = GitState()
        let branch = git(path, ["rev-parse", "--abbrev-ref", "HEAD"])
        if let error = branch.error { state.problem = error; return state }
        state.branch = branch.output == "HEAD" ? "" : branch.output
        let head = git(path, ["log", "-1", "--format=%h%x1f%s%x1f%cr"]).output.components(separatedBy: "\u{1f}")
        if head.count == 3 { (state.head, state.subject, state.when) = (head[0], head[1], head[2]) }
        state.changes = git(path, ["status", "--porcelain", "--untracked-files=all"]).output
            .split(separator: "\n").map(String.init)
        let counts = git(path, ["rev-list", "--left-right", "--count", "HEAD...@{upstream}"])
        if counts.error == nil {
            let parts = counts.output.split(whereSeparator: \.isWhitespace).compactMap { Int($0) }
            if parts.count == 2 { (state.ahead, state.behind, state.upstream) = (parts[0], parts[1], true) }
        }
        return state
    }

    /// Runs git in the repo with no inherited `GIT_*` variable, so the environment cannot point it at another repo.
    nonisolated static func git(_ path: String, _ args: [String]) -> (output: String, error: String?) {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        process.arguments = ["-C", path] + args
        process.environment = ProcessInfo.processInfo.environment.filter { !$0.key.hasPrefix("GIT_") }
            .merging(["GIT_TERMINAL_PROMPT": "0"]) { $1 }
        let out = Pipe()
        let err = Pipe()
        process.standardOutput = out
        process.standardError = err
        process.standardInput = FileHandle.nullDevice
        do { try process.run() } catch { return ("", error.localizedDescription) }
        let data = out.fileHandleForReading.readDataToEndOfFile()
        let errors = err.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        let output = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        guard process.terminationStatus == 0 else {
            let text = String(decoding: errors, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            return (output, text.isEmpty ? "git \(args.first ?? "") failed" : text)
        }
        return (output, nil)
    }
}
