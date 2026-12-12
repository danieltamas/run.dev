// What a press does: daemon actions, the two-press deploy, openSheet edits with their revision, shell and links.
import AppKit
import Foundation
import RunDevCore

extension AppStore {
    // MARK: Service and project actions

    func serviceAction(_ action: String, _ service: ServiceItem) async {
        let before = pending(action, ids: [service.id])
        rowNotes[service.id] = nil
        let record = await run(action, id: "\(action):\(service.id)", target: ["project": service.project, "service": service.name], note: service.id)
        if record == nil || record?.state == "failed" { restore(before) }
    }

    func projectAction(_ action: String, _ project: String) async {
        let ids = projects.first { $0.name == project }?.services.map(\.id) ?? []
        let before = pending(action, ids: ids)
        let record = await run(action, id: "\(action):\(project)", target: ["project": project])
        if record == nil || record?.state == "failed" { restore(before) }
    }

    /// Show the press at once: the daemon's event can take seconds (a dev server boots before it answers), and a row
    /// that does not change looks ignored. Returns the statuses it replaced, so a refused action can put them back.
    private func pending(_ action: String, ids: [String]) -> [String: String] {
        let shown: String? = switch action {
        case "start", "start_project": "starting"
        case "restart": "restarting"
        case "stop", "stop_project": "stopping"
        default: nil
        }
        guard let shown, !demo else { return [:] }
        var before: [String: String] = [:]
        for p in projects.indices {
            for s in projects[p].services.indices where ids.contains(projects[p].services[s].id) {
                let status = projects[p].services[s].status
                // Starting what runs, or stopping what is stopped, changes nothing on the daemon either.
                if (shown == "starting" && status == "running") || (shown == "stopping" && status == "stopped") { continue }
                before[projects[p].services[s].id] = status
                projects[p].services[s].status = shown
            }
        }
        return before
    }

    /// Put back statuses the daemon never changed, unless an event already replaced the pending one.
    private func restore(_ before: [String: String]) {
        for p in projects.indices {
            for s in projects[p].services.indices {
                let service = projects[p].services[s]
                if let status = before[service.id], ["starting", "restarting", "stopping"].contains(service.status) {
                    projects[p].services[s].status = status
                }
            }
        }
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
    /// `note` is the service id whose row shows a failure; without it the failure goes to the banner.
    private func run(_ action: String, id: String, target: [String: Any], args: [String: Any] = [:], note: String? = nil) async -> ActionRecord? {
        func fail(_ text: String) { if let note { rowNotes[note] = text } else { banner = text } }
        if demo { return nil }
        var body: [String: Any] = ["type": "action", "id": id, "action": action, "target": target]
        if !args.isEmpty { body["args"] = args }
        do {
            switch try await request(body) {
            case .actionRecord(let reply):
                if let answer = reply.action?.result?.answer { banner = answer }
                if reply.action?.state == "failed", let reason = reply.action?.reason { fail(reason) }
                return reply.action
            case .error(let error):
                fail(error.message ?? error.code ?? "the daemon refused \(action)")
            default:
                break
            }
        } catch {
            fail("\(error)")
        }
        return nil
    }

    // MARK: Deploy, two presses, one URL at a time

    /// The service with this id (`project/service`) and where it sits in `projects`.
    private func serviceIndex(_ id: String) -> (project: Int, service: Int)? {
        for (p, project) in projects.enumerated() {
            if let s = project.services.firstIndex(where: { $0.id == id }) { return (p, s) }
        }
        return nil
    }

    func service(_ id: String) -> ServiceItem? {
        serviceIndex(id).map { projects[$0.project].services[$0.service] }
    }

    /// The Deploy pill title for a URL: what the next press does.
    func deployTitle(_ service: ServiceItem) -> String {
        if service.deploy?.state == "running" { return "Deploying..." }
        if let title = deployTitles[service.id], let token = deployTokens[service.id], token.expires > Date() { return title }
        return "Deploy"
    }

    /// Drops a prepared deploy: the confirm pill goes away and the token is never used.
    func cancelDeploy(_ id: String) {
        deployTokens[id] = nil
        deployTitles[id] = nil
    }

    /// First press: preflight and a 10 s token. Second press within the token's life: confirm. A press while
    /// the deploy runs starts nothing. `id` is the service id: each URL is its own repo.
    func deployPress(_ id: String) async {
        guard let service = service(id) else { return }
        if service.deploy?.state == "running" { return }
        let target = ["project": service.project, "service": service.name]
        rowNotes[id] = nil
        if let token = deployTokens[id], token.expires > Date() {
            deployTokens[id] = nil
            deployTitles[id] = nil
            markDeployRunning(id)
            deployWatch.insert(id)
            if let record = await runDeployConfirm(id, target: target, token: token.token), record.state == "failed" {
                markDeployFailed(id, record.reason)
            }
            return
        }
        if demo { return }
        do {
            switch try await request(["type": "action", "id": "deploy_prepare:\(id)", "action": "deploy_prepare", "target": target]) {
            // A daemon that does not echo the service (0.4.5 and older) ignores it and would ship another repo.
            case .deployPrepared(let prepared) where prepared.service != service.name:
                rowNotes[id] = "The running daemon is older than this app. Restart it from the footer, then deploy again."
            case .deployPrepared(let prepared):
                let expires = Date(timeIntervalSince1970: Double(prepared.expires_ms ?? 0) / 1000)
                deployTokens[id] = (prepared.token ?? "", expires)
                let commits = prepared.commits ?? 0
                deployTitles[id] = "Press again to deploy \(prepared.branch ?? "main") (\(commits) commit\(commits == 1 ? "" : "s"))"
            case .error(let error):
                let reasons = (error.reasons ?? []).compactMap(\.message)
                rowNotes[id] = reasons.isEmpty ? (error.message ?? "deploy refused") : reasons.joined(separator: "\n")
            default:
                break
            }
        } catch {
            rowNotes[id] = "\(error)"
        }
    }

    private func runDeployConfirm(_ id: String, target: [String: String], token: String) async -> ActionRecord? {
        if demo { return nil }
        do {
            switch try await request(["type": "action", "id": "deploy:\(id)", "action": "deploy_confirm",
                                      "target": target, "args": ["token": token]]) {
            case .actionRecord(let reply): return reply.action
            case .error(let error):
                markDeployFailed(id, error.message ?? "deploy refused")
            default: break
            }
        } catch {
            markDeployFailed(id, "\(error)")
        }
        return nil
    }

    private func markDeployRunning(_ id: String) {
        guard let at = serviceIndex(id) else { return }
        projects[at.project].services[at.service].deploy = DeployItem(state: "running", startedMs: Int(Date().timeIntervalSince1970 * 1000))
    }

    private func markDeployFailed(_ id: String, _ reason: String?) {
        guard let at = serviceIndex(id) else { return }
        projects[at.project].services[at.service].deploy = DeployItem(state: "failed", reason: reason)
    }

    /// Reads helper, mkcert and certificate state for the Proxy pane (QA F-07). It never runs sudo.
    func loadSetupState() {
        Task { setupState = await run("setup_check", id: "setup_check", target: [:])?.result }
    }

    /// The panel's deploy-steps button: the sheet lives in Settings, so this selects the Deploy pane, opens the
    /// sheet there and brings the app forward; the view then opens the Settings window (review C25).
    func editDeployInSettings(_ service: ServiceItem) {
        settingsPane = "deploy"
        openDeploy(service.project, service.name)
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

    /// One URL's deploy steps. A URL without its own starts from `./deploy.sh`, the daemon's default.
    func openDeploy(_ name: String, _ service: String) {
        guard let project = projects.first(where: { $0.name == name }),
              let index = project.config.services.firstIndex(where: { $0.key == service }) else { return }
        var draft = project.config
        if draft.services[index].deploy == nil {
            draft.services[index].deploy = EditableProject.Deploy(steps: [EditableProject.Step(index: 0, argv: "./deploy.sh", timeout: "900")])
        }
        openSheet = SheetState(kind: .deploy(name), draft: draft, revision: project.revision, serviceKey: draft.services[index].uid)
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

    /// The Run.dev shell window: the service's env in a terminal, with its telemetry, repo and actions beside it.
    func openShell(_ service: ServiceItem) {
        if demo { return }
        ShellWindows.show(store: self, service: service)
    }

    /// Terminal runs `rundev shell <service>` from a `.command` file: Launch Services opens it, so no Apple
    /// Events permission is asked.
    func openShellInTerminal(_ service: ServiceItem) {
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
