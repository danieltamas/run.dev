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
        get { SMAppService.mainApp.status == .enabled }
        set {
            do {
                if newValue { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            } catch {
                banner = "Open at login needs the app in /Applications: \(error.localizedDescription)"
            }
        }
    }

    var notifyCrash: Bool {
        get { UserDefaults.standard.object(forKey: "notifyCrash") as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: "notifyCrash") }
    }

    var notifyDeploy: Bool {
        get { UserDefaults.standard.object(forKey: "notifyDeploy") as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: "notifyDeploy") }
    }

    /// D12: `remember_cloak_unlock` in `$RUNDEV_HOME/config.yaml`; the daemon reads it on change.
    var rememberCloakUnlock: Bool {
        get { GlobalConfig.read()["remember_cloak_unlock"] == "true" }
        set { GlobalConfig.write("remember_cloak_unlock", newValue ? "true" : "false") }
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

    func star() {
        starred = true
        UserDefaults.standard.set(true, forKey: "starred")
        NSWorkspace.shared.open(URL(string: "https://github.com/\(AboutModel.repo)")!)
    }

    func sheetTitle(_ sheet: SheetState) -> String {
        switch sheet.kind {
        case .newProject: "New project"
        case .editProject(let name): "Edit \(name)"
        case .newService(let name): "New service in \(name)"
        case .deploy(let name): "Deploy steps of \(name)"
        }
    }

    func sheetDetail(_ sheet: SheetState) -> String? {
        switch sheet.kind {
        case .newProject: "Writes a new file in the rundev projects folder."
        case .editProject, .newService: "Saved to the project file; the terminal dashboard sees it at once."
        case .deploy: "Steps run in order in the repo of the first service."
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

    /// Opens a new copy of the bundle, then quits this one.
    @MainActor static func restart() {
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: configuration) { _, _ in
            Task { @MainActor in NSApp.terminate(nil) }
        }
    }
}

enum MoreApps {
    struct App { let name: String; let line: String; let url: String }
    static let all = [
        App(name: "Agencil", line: "A council of coding agents in the menu bar", url: "https://github.com/danieltamas/agencil"),
        App(name: "MacMax", line: "Keeps your Mac fast", url: "https://github.com/danieltamas/macmax"),
        App(name: "Bton", line: "Your team's pull requests, one button away", url: "https://github.com/danieltamas/bton"),
    ]

    @MainActor static func open(_ app: App) {
        if let url = URL(string: app.url) { NSWorkspace.shared.open(url) }
    }
}
