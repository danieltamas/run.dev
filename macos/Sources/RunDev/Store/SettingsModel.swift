// What Settings reads and writes outside the project files: the look, the login item, notification
// switches, the Cloak unlock setting, the sheet frame, and the app's own lifecycle.
import AppKit
import Foundation
import MacKit
import RunDevCore
import ServiceManagement

extension AppStore {
    var look: Look {
        get { Appearance.shared.look }
        set { Appearance.shared.look = newValue }
    }

    var openAtLogin: Bool {
        get { _ = settingsRevision; return SMAppService.mainApp.status == .enabled }
        set {
            defer { settingsRevision += 1 }
            do {
                if newValue { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            } catch {
                banner = "Open at login needs the app in /Applications: \(error.localizedDescription)"
            }
        }
    }

    var notifyCrash: Bool {
        get { _ = settingsRevision; return UserDefaults.standard.object(forKey: "notifyCrash") as? Bool ?? true }
        set { settingsRevision += 1; UserDefaults.standard.set(newValue, forKey: "notifyCrash") }
    }

    var notifyDeploy: Bool {
        get { _ = settingsRevision; return UserDefaults.standard.object(forKey: "notifyDeploy") as? Bool ?? true }
        set { settingsRevision += 1; UserDefaults.standard.set(newValue, forKey: "notifyDeploy") }
    }

    /// D12: `remember_cloak_unlock` in `$RUNDEV_HOME/config.yaml`; the daemon reads it on change.
    var rememberCloakUnlock: Bool {
        get { _ = settingsRevision; return GlobalConfig.read()["remember_cloak_unlock"] == "true" }
        set { settingsRevision += 1; GlobalConfig.write("remember_cloak_unlock", newValue ? "true" : "false") }
    }

    func isCloakProtected(_ project: ProjectItem) -> Bool {
        for service in project.config.services where !service.path.isEmpty {
            var folder = URL(fileURLWithPath: service.path)
            while folder.path != "/" {
                if FileManager.default.fileExists(atPath: folder.appendingPathComponent(".cloak").path) { return true }
                folder.deleteLastPathComponent()
            }
        }
        return false
    }

    func runSetupInTerminal() {
        let script = FileManager.default.temporaryDirectory.appendingPathComponent("rundev-setup.command")
        let body = "#!/bin/sh\nexport PATH=\"$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\"\nrundev setup\n"
        do {
            try body.write(to: script, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: script.path)
            NSWorkspace.shared.open(script)
        } catch {
            banner = "cannot open Terminal: \(error.localizedDescription)"
        }
    }

    /// Stars the repository with the owner's own logged-in `gh`, as Agencil does (RepoStar): no browser, nothing
    /// sent anywhere else. GitHub answers 204 on success; anything else leaves the offer up with the reason.
    func star() {
        guard !starring else { return }
        starring = true
        Task {
            let status = await Self.gh(["api", "-i", "-X", "PUT", "user/starred/\(AboutModel.repo)"])
            starring = false
            if status == 204 {
                starred = true
                UserDefaults.standard.set(true, forKey: "starred")
            } else {
                banner = "Could not star \(AboutModel.repo): is gh installed and logged in?"
            }
        }
    }

    /// Asks GitHub once per launch whether the owner already starred it, so a star given elsewhere hides the offer.
    func refreshStar() async {
        guard !starred, !demo else { return }
        if await Self.gh(["api", "-i", "user/starred/\(AboutModel.repo)"]) == 204 {
            starred = true
            UserDefaults.standard.set(true, forKey: "starred")
        }
    }

    /// Runs `gh` off the main actor and returns the HTTP status on `gh api -i`'s first line.
    nonisolated static func gh(_ arguments: [String]) async -> Int? {
        await Task.detached {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
            process.arguments = ["gh"] + arguments
            var environment = ProcessInfo.processInfo.environment
            environment["GH_HOST"] = "github.com"
            environment["PATH"] = "/opt/homebrew/bin:/usr/local/bin:" + (environment["PATH"] ?? "/usr/bin:/bin")
            process.environment = environment
            let pipe = Pipe()
            process.standardOutput = pipe
            process.standardError = FileHandle.nullDevice
            guard (try? process.run()) != nil else { return nil }
            let output = pipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            let line = String(decoding: output, as: UTF8.self).split(whereSeparator: \.isNewline).first ?? ""
            guard line.hasPrefix("HTTP/") else { return nil }
            return line.split(separator: " ").dropFirst().first.flatMap { Int($0) }
        }.value
    }

    func sheetTitle(_ sheet: SheetState) -> String {
        switch sheet.kind {
        case .newProject: "New project"
        case .editProject(let name): "Edit \(name)"
        case .newService(let name): "New service in \(name)"
        case .editService: "Edit \(sheet.draft.services.first { $0.uid == sheet.serviceKey }?.key ?? "service")"
        case .deploy: "Deploy steps of \(sheet.draft.services.first { $0.uid == sheet.serviceKey }?.key ?? "service")"
        }
    }

    func sheetDetail(_ sheet: SheetState) -> String? {
        switch sheet.kind {
        case .newProject: "Writes a new file in the rundev projects folder."
        case .editProject, .newService, .editService: "Saved to the project file; the terminal dashboard sees it at once."
        case .deploy: "Steps run in order in this URL's own repo, from its folder."
        }
    }

    var sheetFooter: ModalFooter {
        ModalFooter(secondary: .init(title: "Cancel") { [weak self] in self?.closeSheet() },
                    primary: .init(title: "Save") { [weak self] in self?.saveInBackground() })
    }
}

/// `$RUNDEV_HOME/config.yaml`, flat `key: value` lines; other lines are kept as they are.
enum GlobalConfig {
    static var path: URL { rundevHome().appendingPathComponent("config.yaml") }

    static func read() -> [String: String] {
        guard let text = try? String(contentsOf: path, encoding: .utf8) else { return [:] }
        var values: [String: String] = [:]
        for line in text.split(separator: "\n") {
            let parts = line.split(separator: ":", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            if parts.count == 2 { values[parts[0]] = parts[1] }
        }
        return values
    }

    static func write(_ key: String, _ value: String) {
        let text = (try? String(contentsOf: path, encoding: .utf8)) ?? ""
        var lines = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init).filter { !$0.isEmpty }
        if let index = lines.firstIndex(where: { $0.hasPrefix("\(key):") }) {
            lines[index] = "\(key): \(value)"
        } else {
            lines.append("\(key): \(value)")
        }
        try? FileManager.default.createDirectory(at: path.deletingLastPathComponent(), withIntermediateDirectories: true)
        let staged = path.appendingPathExtension("tmp")
        try? (lines.joined(separator: "\n") + "\n").write(to: staged, atomically: false, encoding: .utf8)
        _ = try? FileManager.default.replaceItemAt(path, withItemAt: staged)
        if !FileManager.default.fileExists(atPath: path.path) { try? FileManager.default.moveItem(at: staged, to: path) }
    }
}

enum AppLifecycle {
    @MainActor static func quit() { NSApp.terminate(nil) }

    /// A menu bar app is never frontmost: without this, Settings opens behind every other window.
    @MainActor static func activate() { NSApp.activate(ignoringOtherApps: true) }

    /// Quits, and a detached shell opens the bundle a second later, as Agencil does: by then this copy is gone, so
    /// the bundle at this path (after an update, the new version) starts instead of this one being re-activated.
    @MainActor static func restart() {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        process.arguments = ["-c", "sleep 1; /usr/bin/open -n \"$1\"", "rundev-restart", Bundle.main.bundlePath]
        guard (try? process.run()) != nil else { return }
        NSApp.terminate(nil)
    }
}

