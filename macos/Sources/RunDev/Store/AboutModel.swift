// About and the update path: the version line, the standing against the latest release, and Update only
// from the two install folders. The release check runs at most every 15 minutes and backs off on 403/429.
import Foundation
import Observation

@MainActor
@Observable
final class AboutModel {
    /// The app version: Info.plist when bundled, else the version this source tree builds (Cargo.toml).
    nonisolated static let version: String = {
        (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "0.4.3"
    }()
    nonisolated static let repo = "danieltamas/run.dev"
    static let checkInterval: TimeInterval = 15 * 60

    var latest: String?
    var checking = false
    var updateLog: String?
    /// From the press until the new copy opens: the button reads "Updating..." and a second press does nothing.
    var updating = false
    @ObservationIgnored private var installer: Process?
    @ObservationIgnored private var nextCheck = Date.distantPast
    @ObservationIgnored private var backoff: TimeInterval = 15 * 60

    init() {
        latest = ProcessInfo.processInfo.environment["RUNDEV_LATEST_RELEASE"]
    }

    /// Where the app believes it runs from; `RUNDEV_APP_PATH_OVERRIDE` sets it for tests.
    var appPath: String {
        ProcessInfo.processInfo.environment["RUNDEV_APP_PATH_OVERRIDE"] ?? Bundle.main.bundlePath
    }

    var standing: String {
        guard let latest, Self.parse(latest) != nil else { return "unknown" }
        return Self.compare(Self.version, latest) < 0 ? "behind" : "latest"
    }

    /// Update replaces the bundle in place, so it is offered only from /Applications or ~/Applications.
    var updateOffered: Bool {
        guard standing == "behind" else { return false }
        let home = ProcessInfo.processInfo.environment["HOME"] ?? FileManager.default.homeDirectoryForCurrentUser.path
        let folder = URL(fileURLWithPath: appPath).standardizedFileURL.deletingLastPathComponent().path
        return folder == "/Applications" || folder == URL(fileURLWithPath: home).appendingPathComponent("Applications").path
    }

    var versionLine: String {
        switch standing {
        case "latest": "Run.dev \(Self.version), the latest release"
        case "behind": "Run.dev \(Self.version); \(latest ?? "") is available"
        default: "Run.dev \(Self.version)"
        }
    }

    var json: [String: Any] {
        ["version": Self.version, "standing": standing, "update_offered": updateOffered]
    }

    /// `[major, minor, patch]` of "1.2.3", "v1.2.3" or "1.2.3-beta"; nil for anything else. A release feed is
    /// outside input: a malformed tag gives "unknown" standing, never a crash (review C6).
    nonisolated static func parse(_ value: String) -> [Int]? {
        var text = Substring(value)
        if text.first == "v" { text = text.dropFirst() }
        let pieces = text.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
        let core = pieces.first ?? ""
        // A prerelease suffix must be present after its "-" and use only semver characters (fix review, C6).
        if pieces.count == 2, pieces[1].isEmpty || !pieces[1].allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-") }) {
            return nil
        }
        let parts = core.split(separator: ".", omittingEmptySubsequences: false).map { Int($0) }
        guard parts.count == 3, parts.allSatisfy({ ($0 ?? -1) >= 0 }) else { return nil }
        return parts.compactMap { $0 }
    }

    /// -1, 0 or 1 by numeric major.minor.patch; a version that does not parse sorts first.
    nonisolated static func compare(_ a: String, _ b: String) -> Int {
        let left = parse(a) ?? [], right = parse(b) ?? []
        if left == right { return 0 }
        return left.lexicographicallyPrecedes(right) ? -1 : 1
    }

    /// The shared release check. Silent: a failure keeps the last answer.
    func check(force: Bool = false) async {
        if ProcessInfo.processInfo.environment["RUNDEV_LATEST_RELEASE"] != nil { return }
        guard force || Date() >= nextCheck, !checking else { return }
        checking = true
        defer { checking = false }
        var request = URLRequest(url: URL(string: "https://api.github.com/repos/\(Self.repo)/releases/latest")!)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.timeoutInterval = 15
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              let status = (response as? HTTPURLResponse)?.statusCode else {
            nextCheck = Date().addingTimeInterval(Self.checkInterval)
            return
        }
        if status == 403 || status == 429 {
            backoff = min(backoff * 2, 6 * 60 * 60)
            nextCheck = Date().addingTimeInterval(backoff)
            return
        }
        backoff = Self.checkInterval
        nextCheck = Date().addingTimeInterval(Self.checkInterval)
        if status == 200 {
            // A malformed answer clears the last one, so no update is offered from stale data (fix review, C6).
            let tag = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])?["tag_name"] as? String
            latest = tag.flatMap { Self.parse($0) == nil ? nil : $0 }
        }
    }

    /// Downloads the latest release's zip and SHA256SUMS, then runs the bundled installer with both (review
    /// C21). The installer checks the checksum, the signature and the signing certificate before anything from
    /// the zip runs, swaps the app, and opens the new one. Output goes to `update.log`, opened with O_NOFOLLOW so
    /// a planted link cannot redirect it.
    func installUpdate() {
        guard !updating else { return }
        updating = true
        Task {
            await downloadAndInstall()
            // Still updating only while the installer runs; any earlier stop ends it.
            if installer == nil { updating = false }
        }
    }

    private func downloadAndInstall() async {
        guard updateOffered, let latest, let numbers = Self.parse(latest),
              let script = Bundle.main.url(forResource: "install", withExtension: "sh") else {
            updateLog = "the update is offered only for the app in /Applications or ~/Applications"
            return
        }
        let version = numbers.map(String.init).joined(separator: ".")
        let asset = "RunDev-\(version).zip"
        let base = "https://github.com/\(Self.repo)/releases/download/\(latest)/"
        updateLog = "downloading \(asset)"
        do {
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("rundev-update-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false,
                                                    attributes: [.posixPermissions: 0o700])
            let (sums, _) = try await URLSession.shared.data(from: URL(string: base + "SHA256SUMS")!)
            guard let line = String(decoding: sums, as: UTF8.self).split(separator: "\n")
                .first(where: { $0.hasSuffix(" \(asset)") || $0.hasSuffix("*\(asset)") }),
                  let sum = line.split(separator: " ").first else {
                updateLog = "the release has no checksum for \(asset)"
                return
            }
            let (download, _) = try await URLSession.shared.download(from: URL(string: base + asset)!)
            let zip = folder.appendingPathComponent(asset)
            try FileManager.default.moveItem(at: download, to: zip)
            runInstaller(script, ["--zip", zip.path, "--sha256", String(sum),
                                  "--root", URL(fileURLWithPath: appPath).deletingLastPathComponent().path])
        } catch {
            updateLog = "the download failed: \(error.localizedDescription)"
        }
    }

    private func runInstaller(_ script: URL, _ arguments: [String]) {
        let logURL = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/RunDev-update.log")
        try? FileManager.default.createDirectory(at: logURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        let fd = open(logURL.path, O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { updateLog = "cannot write \(logURL.path)"; return }
        let log = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/bash")
        process.arguments = [script.path] + arguments
        process.standardOutput = log
        process.standardError = log
        process.terminationHandler = { [weak self] finished in
            let status = finished.terminationStatus
            Task { @MainActor in
                guard status == 0 else {
                    self?.updating = false
                    self?.updateLog = "The update failed (exit \(status)); see \(logURL.path)"
                    return
                }
                // The new bundle is in place: this copy quits and the new one opens (the installer's own `open`
                // only re-activates this still-running copy).
                self?.updateLog = "Updated; restarting..."
                AppLifecycle.restart()
            }
        }
        do {
            try process.run()
            installer = process
            updateLog = "Installing \(URL(fileURLWithPath: arguments[1]).lastPathComponent)..."
        } catch {
            updateLog = "the installer did not start: \(error.localizedDescription)"
        }
    }
}
