// What a press does: daemon actions, the two-press deploy, openSheet edits with their revision, shell and links.
import AppKit
import Foundation
import RunDevCore

extension AppStore {
    // MARK: Service and project actions

    func serviceAction(_ action: String, _ service: ServiceItem) async {
        await run(action, id: "\(action):\(service.id)", target: ["project": service.project, "service": service.name])
    }

    func projectAction(_ action: String, _ project: String) async {
        await run(action, id: "\(action):\(project)", target: ["project": project])
    }

    /// Asks Claude about the service through the daemon. It can take tens of seconds, so the card shows that it
    /// runs, then the answer or why there is none; it never goes to the one-line error banner.
    func diagnose(_ service: ServiceItem) async {
        diagnosis = Diagnosis(service: service.id)
        if demo { return }
        let body: [String: Any] = ["type": "action", "id": "diagnose:\(service.id)", "action": "diagnose",
                                   "target": ["project": service.project, "service": service.name],
                                   "args": ["question": "Why is \(service.name) \(service.status)? What should I do?"]]
        let outcome: Diagnosis.Outcome
        do {
            switch try await request(body) {
            case .actionRecord(let reply):
                if let answer = reply.action?.result?.answer {
                    outcome = .answer(answer)
                } else {
                    outcome = .failed(reply.action?.reason ?? "no answer came back")
                }
            case .error(let error):
                outcome = .failed(error.message ?? error.code ?? "the daemon refused diagnose")
            default:
                outcome = .failed("no answer came back")
            }
        } catch {
            outcome = .failed("\(error)")
        }
        // A newer Diagnose for another service owns the card now.
        if diagnosis?.service == service.id { diagnosis?.outcome = outcome }
    }

    /// The Logs tab with only this service's lines, as Tab on a service does in the terminal dashboard.
    func showLogs(_ service: ServiceItem) {
        logFocus = "service:\(service.id)"
        filter = "all"
        search = ""
        tab = .logs
    }

    @discardableResult
    private func run(_ action: String, id: String, target: [String: Any], args: [String: Any] = [:]) async -> ActionRecord? {
        if demo { return nil }
        var body: [String: Any] = ["type": "action", "id": id, "action": action, "target": target]
        if !args.isEmpty { body["args"] = args }
        do {
            switch try await request(body) {
            case .actionRecord(let reply):
                if let answer = reply.action?.result?.answer { banner = answer }
                if reply.action?.state == "failed", let reason = reply.action?.reason { banner = reason }
                return reply.action
            case .error(let error):
                banner = error.message ?? error.code ?? "the daemon refused \(action)"
            default:
                break
            }
        } catch {
            banner = "\(error)"
        }
        return nil
    }

    // MARK: Deploy, two presses

    /// The Deploy pill title for a project: what the next press does.
    func deployTitle(_ project: ProjectItem) -> String {
        if project.deploy?.state == "running" { return "Deploying..." }
        if let title = deployTitles[project.name], let token = deployTokens[project.name], token.expires > Date() { return title }
        return "Deploy"
    }

    /// First press: preflight and a 10 s token. Second press within the token's life: confirm. A press while
    /// the deploy runs starts nothing.
    /// Drops a prepared deploy: the confirm pill goes away and the token is never used.
    func cancelDeploy(_ name: String) {
        deployTokens[name] = nil
        deployTitles[name] = nil
    }

    func deployPress(_ name: String) async {
        guard let project = projects.first(where: { $0.name == name }) else { return }
        if project.deploy?.state == "running" { return }
        if let token = deployTokens[name], token.expires > Date() {
            deployTokens[name] = nil
            deployTitles[name] = nil
            markDeployRunning(name)
            if let record = await runDeployConfirm(name, token: token.token), record.state == "failed" {
                markDeployFailed(name, record.reason)
            }
            return
        }
        if demo { return }
        do {
            switch try await request(["type": "action", "id": "deploy_prepare:\(name)", "action": "deploy_prepare",
                                      "target": ["project": name]]) {
            case .deployPrepared(let prepared):
                let expires = Date(timeIntervalSince1970: Double(prepared.expires_ms ?? 0) / 1000)
                deployTokens[name] = (prepared.token ?? "", expires)
                let commits = prepared.commits ?? 0
                deployTitles[name] = "Press again to deploy \(prepared.branch ?? "main") (\(commits) commit\(commits == 1 ? "" : "s"))"
            case .error(let error):
                let reasons = (error.reasons ?? []).compactMap(\.message)
                banner = reasons.isEmpty ? (error.message ?? "deploy refused") : reasons.joined(separator: "; ")
            default:
                break
            }
        } catch {
            banner = "\(error)"
        }
    }

    private func runDeployConfirm(_ name: String, token: String) async -> ActionRecord? {
        if demo { return nil }
        do {
            switch try await request(["type": "action", "id": "deploy:\(name)", "action": "deploy_confirm",
                                      "target": ["project": name], "args": ["token": token]]) {
            case .actionRecord(let reply): return reply.action
            case .error(let error):
                markDeployFailed(name, error.message ?? "deploy refused")
            default: break
            }
        } catch {
            markDeployFailed(name, "\(error)")
        }
        return nil
    }

    private func markDeployRunning(_ name: String) {
        guard let p = projects.firstIndex(where: { $0.name == name }) else { return }
        projects[p].deploy = DeployItem(state: "running", startedMs: Int(Date().timeIntervalSince1970 * 1000))
    }

    private func markDeployFailed(_ name: String, _ reason: String?) {
        guard let p = projects.firstIndex(where: { $0.name == name }) else { return }
        projects[p].deploy = DeployItem(state: "failed", reason: reason)
        banner = reason
    }

    /// Reads helper, mkcert and certificate state for the Proxy pane (QA F-07). It never runs sudo.
    func loadSetupState() {
        Task { setupState = await run("setup_check", id: "setup_check", target: [:])?.result }
    }

    /// The panel's deploy-steps button: the sheet lives in Settings, so this selects the Deploy pane, opens the
    /// sheet there and brings the app forward; the view then opens the Settings window (review C25).
    func editDeployInSettings(_ name: String) {
        settingsPane = "deploy"
        openDeploy(name)
        NSApp.activate()
    }

    // MARK: Sheets

    func openNewProject() {
        var draft = EditableProject()
        draft.services = [EditableProject.Service(key: "web")]
        openSheet = SheetState(kind: .newProject, draft: draft, revision: "new")
        banner = nil
    }

    func openEditProject(_ name: String) {
        guard let project = projects.first(where: { $0.name == name }) else { return }
        openSheet = SheetState(kind: .editProject(name), draft: project.config, revision: project.revision)
        banner = nil
    }

    /// One service's own sheet: its folder, command, port, domain, node version and env.
    func openEditService(_ name: String, _ uid: String) {
        guard let project = projects.first(where: { $0.name == name }) else { return }
        openSheet = SheetState(kind: .editService(name), draft: project.config, revision: project.revision, serviceKey: uid)
        banner = nil
    }

    func openNewService(_ name: String) {
        guard let project = projects.first(where: { $0.name == name }) else { return }
        var draft = project.config
        // The first free "serviceN": a count-based name could repeat an existing key and replace it (review C5).
        let taken = Set(draft.services.map(\.key))
        let key = (1...).lazy.map { "service\($0)" }.first { !taken.contains($0) }!
        draft.services.append(EditableProject.Service(key: key))
        openSheet = SheetState(kind: .newService(name), draft: draft, revision: project.revision, serviceKey: key)
        banner = nil
    }

    func openDeploy(_ name: String) {
        guard let project = projects.first(where: { $0.name == name }) else { return }
        var draft = project.config
        if !draft.hasDeploy {
            draft.hasDeploy = true
            draft.steps = [EditableProject.Step(index: 0, argv: "./deploy.sh")]
        }
        openSheet = SheetState(kind: .deploy(name), draft: draft, revision: project.revision)
        banner = nil
    }

    /// Saves the openSheet. A `stale` refusal reloads the project, shows the banner and keeps the openSheet open.
    func saveSheet() async {
        guard let current = openSheet else { return }
        if demo { openSheet = nil; return }
        let name: String
        switch current.kind {
        case .newProject: name = current.draft.name
        case .editProject(let n), .newService(let n), .editService(let n), .deploy(let n): name = n
        }
        if let problem = current.draft.problem {
            banner = problem
            return
        }
        do {
            switch try await request(["type": "edit", "project": name, "revision": current.revision, "config": current.draft.json]) {
            case .edited:
                openSheet = nil
                banner = nil
            case .error(let error) where error.code == "stale":
                if let snapshot = error.snapshot?.snapshot { apply(.snapshot(snapshot)) }
                // The draft and its revision are reloaded together: keeping the old draft with the new revision
                // would let a second Save overwrite the other client's change (review C1). A new service the
                // user is adding is kept on top of the fresh project.
                // A new project keeps revision "new": the name is taken, and saving again must still refuse.
                if case .newProject = current.kind {
                    // nothing to reload
                } else if let fresh = projects.first(where: { $0.name == name }) {
                    var draft = fresh.config
                    if case .newService = current.kind,
                       let added = current.draft.services.first(where: { $0.uid == current.serviceKey }),
                       !draft.services.contains(where: { $0.key == added.key }) {
                        // Its id must not repeat a fresh service's, or its fields would edit that one (finding 8).
                        let taken = Set(draft.services.map(\.uid))
                        let uid = taken.contains(added.uid)
                            ? (1...).lazy.map { "service\($0)" }.first { !taken.contains($0) }! : added.uid
                        var kept = EditableProject.Service(key: added.key, uid: uid)
                        kept.path = added.path
                        kept.command = added.command
                        kept.port = added.port
                        kept.subdomain = added.subdomain
                        kept.env = added.env
                        kept.nodeVersion = added.nodeVersion
                        draft.services.append(kept)
                        openSheet?.serviceKey = uid
                    }
                    openSheet?.draft = draft
                    openSheet?.revision = fresh.revision
                }
                banner = Self.staleBanner
            case .error(let error):
                banner = error.message ?? "the daemon refused the save"
            default:
                break
            }
        } catch {
            banner = "\(error)"
        }
    }

    func closeSheet() {
        openSheet = nil
        banner = nil
    }

    // MARK: Shell and links

    /// Terminal runs `rundev shell <service>` from a `.command` file: Launch Services opens it, so no Apple
    /// Events permission is asked.
    func openShell(_ service: ServiceItem) {
        let script = FileManager.default.temporaryDirectory.appendingPathComponent("rundev-shell-\(service.project)-\(service.name).command")
        func quoted(_ text: String) -> String { "'" + text.replacingOccurrences(of: "'", with: "'\\''") + "'" }
        do {
            // The same binary the app starts the daemon with, by absolute path: a bare `rundev` found an old
            // 0.3 build in ~/.cargo/bin that has no `shell` command.
            let body = "#!/bin/sh\nexec \(quoted(try DaemonLauncher.binary())) shell \(quoted(service.id))\n"
            try body.write(to: script, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: script.path)
            NSWorkspace.shared.open(script)
        } catch {
            banner = "cannot open a shell: \(error.localizedDescription)"
        }
    }

    func openDomain(_ domain: String) {
        guard !domain.isEmpty, let url = URL(string: "https://\(domain)") else { return }
        NSWorkspace.shared.open(url)
    }
}
