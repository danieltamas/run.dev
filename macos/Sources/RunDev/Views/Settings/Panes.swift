import MacKit
import SwiftUI

struct GeneralPane: View {
    let store: AppStore

    var body: some View {
        PaneHeader(symbol: "gearshape", eyebrow: "General", color: Theme.textSecondary, title: "General",
                   detail: "How Run.dev looks and starts.")
        SettingsCard(title: "Look") {
            HStack(spacing: Space.s) {
                ForEach(Look.allCases) { look in
                    SegmentChip(title: Format.lookTitle(look), selected: store.look == look) { store.look = look }
                        .probe("look-\(look.rawValue)")
                }
            }
        }
        SettingsCard(title: "Open at login", detail: "Starts the menu bar app when you log in. Services start only when you start them.") {
            SwitchRow(title: "Open at login", isOn: Binding(get: { store.openAtLogin }, set: { store.openAtLogin = $0 }))
                .probe("open-at-login", role: "switch")
        }
    }
}

struct ProjectsPane: View {
    let store: AppStore

    var body: some View {
        PaneHeader(symbol: "folder", eyebrow: "Projects", color: Theme.accent, title: "Projects",
                   detail: "Each project is one file in the rundev projects folder; the terminal dashboard edits the same files.")
        ChipButton(title: "New project", prominent: true, symbol: "plus") { store.openNewProject() }
            .probe("new-project")
        ForEach(store.projects) { project in
            SettingsCard(title: project.name, detail: project.domain) {
                ChipButton(title: "Edit", symbol: "pencil") { store.openEditProject(project.name) }
                    .probe("edit", row: project.row)
            } content: {
                VStack(alignment: .leading, spacing: Space.s) {
                    ForEach(project.config.services) { service in
                        SettingsRow(title: service.key, detail: "\(service.command)  :\(service.port)") {
                            Text(service.subdomain.isEmpty ? project.domain : "\(service.subdomain).\(project.domain)")
                                .font(.house.mono).foregroundStyle(Theme.textSecondary).lineLimit(1)
                        }
                        .probe("service-\(service.key)", row: project.row, role: "row", binding: "services.*")
                    }
                    ChipButton(title: "New service", symbol: "plus") { store.openNewService(project.name) }
                        .probe("new-service", row: project.row)
                }
            }
        }
    }
}

struct DeployPane: View {
    let store: AppStore

    var body: some View {
        PaneHeader(symbol: "arrow.up.circle", eyebrow: "Deploy", color: Theme.accent, title: "Deploy",
                   detail: "Steps run in the project's repo, one after another, each with its own timeout.")
        ForEach(store.projects) { project in
            SettingsCard(title: project.name, detail: project.config.hasDeploy
                         ? "\(project.config.branch), env \(project.config.deployEnv)" : "No deploy steps") {
                ChipButton(title: project.config.hasDeploy ? "Edit" : "Add deploy", symbol: "slider.horizontal.3") {
                    store.openDeploy(project.name)
                }
                .probe("edit-deploy", row: project.row)
            } content: {
                VStack(alignment: .leading, spacing: Space.xs) {
                    ForEach(project.config.steps) { step in
                        SettingsRow(title: step.argv, detail: "timeout \(step.timeout) s") { EmptyView() }
                            .probe("step-\(step.index)", row: project.row, role: "row", binding: "deploy.steps.*")
                    }
                }
            }
        }
    }
}

struct ProxyPane: View {
    let store: AppStore

    var body: some View {
        PaneHeader(symbol: "lock.shield", eyebrow: "Proxy and certificates", color: Theme.ok, title: "Proxy and certificates",
                   detail: "Local domains with real HTTPS, served by the rundev daemon.")
        SettingsCard(title: "Proxy", detail: store.proxyLine) { EmptyView() }
        SettingsCard(title: "State") {
            VStack(alignment: .leading, spacing: Space.s) {
                SettingsRow(title: "Privileged helper", detail: Format.helperState(store.setupState?.helper)) { EmptyView() }
                    .probeText("helper-state", Format.helperState(store.setupState?.helper))
                SettingsRow(title: "mkcert", detail: Format.mkcertState(store.setupState?.mkcert)) { EmptyView() }
                ForEach(store.setupState?.certificates ?? [], id: \.domain) { certificate in
                    SettingsRow(title: certificate.domain ?? "", detail: Format.expiry(certificate.expires)) { EmptyView() }
                }
            }
        }
        .onAppear { store.loadSetupState() }
        SettingsCard(title: "Privileged helper and mkcert",
                     detail: "rundev setup installs the hosts helper, the port forward and mkcert. It asks for your admin password in Terminal.") {
            VStack(alignment: .leading, spacing: Space.s) {
                InstallLine(command: "rundev setup")
                ChipButton(title: "Open Terminal and run it", symbol: "terminal") { store.runSetupInTerminal() }
                    .probe("run-setup")
            }
        }
    }
}

struct CloakPane: View {
    let store: AppStore

    var body: some View {
        PaneHeader(symbol: "key", eyebrow: "Cloak", color: Theme.ok, title: "Cloak",
                   detail: "A project with a .cloak marker gets its secrets from the Cloak vault at start.")
        ForEach(store.projects) { project in
            SettingsRow(title: project.name, detail: store.isCloakProtected(project) ? "Protected by Cloak" : "Not protected") { EmptyView() }
        }
        SettingsCard(title: "Remember Cloak unlock until sleep or lock",
                     detail: "Off: Touch ID on every start. On: one unlock lasts until the Mac sleeps or locks.") {
            SwitchRow(title: "Remember unlock", isOn: Binding(get: { store.rememberCloakUnlock }, set: { store.rememberCloakUnlock = $0 }))
                .probe("remember-cloak", role: "switch")
        }
    }
}

struct NotificationsPane: View {
    let store: AppStore

    var body: some View {
        PaneHeader(symbol: "bell", eyebrow: "Notifications", color: Theme.warn, title: "Notifications",
                   detail: "Run.dev tells you when something needs you, never more.")
        SettingsCard(title: "When a service crashes") {
            SwitchRow(title: "Notify", isOn: Binding(get: { store.notifyCrash }, set: { store.notifyCrash = $0 }))
                .probe("notify-crash", role: "switch")
        }
        SettingsCard(title: "When a deploy finishes") {
            SwitchRow(title: "Notify", isOn: Binding(get: { store.notifyDeploy }, set: { store.notifyDeploy = $0 }))
                .probe("notify-deploy", role: "switch")
        }
    }
}

struct AgentAccessPane: View {
    var body: some View {
        PaneHeader(symbol: "cpu", eyebrow: "Agent access", color: Theme.accent2, title: "Agent access",
                   detail: "Coding agents drive Run.dev through the rundev CLI. Every command answers in JSON with --json.")
        SettingsCard(title: "Status as JSON") { InstallLine(command: "rundev status --json") }
        SettingsCard(title: "Logs of one service") { InstallLine(command: "rundev logs <project>/<service> --json") }
        SettingsCard(title: "The agent skill", detail: "Copy rundev/SKILL.md into a project so its agent knows the commands.") { EmptyView() }
    }
}

struct MoreAppsPane: View {
    var body: some View {
        PaneHeader(symbol: "square.grid.2x2", eyebrow: "More apps", color: Theme.accent2, title: "More apps",
                   detail: "Small Mac tools from the same workshop.")
        ForEach(MoreApps.all, id: \.name) { app in
            SettingsRow(title: app.name, detail: app.line) {
                LinkButton(title: "Open") { MoreApps.open(app) }
            }
        }
    }
}

struct AboutPane: View {
    let store: AppStore

    var body: some View {
        AboutView(store: store)
    }
}

/// The version line, the standing against the latest release, and Update when it is offered.
struct AboutView: View {
    let store: AppStore

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            PaneHeader(symbol: "info.circle", eyebrow: "About", color: Theme.textSecondary, title: "Run.dev",
                       detail: "The local dev environment: services, domains, HTTPS and deploys.")
            Text(store.about.versionLine).font(.house.body).foregroundStyle(Theme.textPrimary)
                .probeText("version-line", store.about.versionLine)
            HStack(spacing: Space.s) {
                if store.about.updateOffered {
                    PillButton(title: "Update to \(store.about.latest ?? "")", symbol: "arrow.down") { store.about.installUpdate() }
                        .probe("update")
                }
                AsyncPillButton(title: "Check for updates", prominent: false, id: "check-update", action: store.pressCheckUpdate())
                    .probe("check-update")
            }
            if let log = store.about.updateLog {
                Text(log).font(.house.meta).foregroundStyle(Theme.textSecondary)
            }
        }
    }
}
