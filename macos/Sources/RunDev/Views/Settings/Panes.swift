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
            SettingsCard(title: project.name, detail: project.services.count == 1 ? "1 service" : "\(project.services.count) services") {
                ChipButton(title: "Rename", symbol: "pencil") { store.openEditProject(project.name) }
                    .probe("edit", row: project.row)
            } content: {
                VStack(alignment: .leading, spacing: Space.s) {
                    ForEach(project.config.services) { service in
                        SettingsRow(title: service.key, detail: "\(service.command)  :\(service.port)") {
                            HStack(spacing: Space.s) {
                                Text(project.services.first { $0.name == service.key }?.domain ?? service.subdomain)
                                    .font(.house.mono).foregroundStyle(Theme.textSecondary).lineLimit(1)
                                ChipButton(title: "Edit", symbol: "pencil") { store.openEditService(project.name, service.uid) }
                                    .probe("edit-service-\(service.key)", row: project.row)
                            }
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
                   detail: "Each URL is its own repo. Its steps run there, one after another, each with its own timeout.")
        ForEach(store.projects) { project in
            ForEach(project.config.services) { draft in
                let row = "service:\(project.name)/\(draft.key)"
                SettingsCard(title: draft.key, detail: deployDetail(project, draft)) {
                    ChipButton(title: draft.deploy == nil ? "Add steps" : "Edit", symbol: "slider.horizontal.3") {
                        store.openDeploy(project.name, draft.key)
                    }
                    .probe("edit-deploy", row: row)
                } content: {
                    VStack(alignment: .leading, spacing: Space.xs) {
                        ForEach(draft.deploy?.steps ?? []) { step in
                            SettingsRow(title: step.argv, detail: "timeout \(step.timeout) s") { EmptyView() }
                                .probe("step-\(step.index)", row: row, role: "row", binding: "services.*.deploy.steps.*")
                        }
                    }
                }
            }
        }
    }

    private func deployDetail(_ project: ProjectItem, _ draft: EditableProject.Service) -> String {
        if let deploy = draft.deploy { return "\(project.name) - \(deploy.branch), env \(deploy.env)" }
        let deployable = project.services.first { $0.name == draft.key }?.deployable ?? false
        return "\(project.name) - " + (deployable ? "./deploy.sh from main" : "No deploy steps")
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

struct AboutPane: View {
    let store: AppStore

    var body: some View {
        AboutView(store: store)
    }
}

/// The version line, the standing against the latest release, and Update when it is offered.
struct AboutView: View {
    let store: AppStore

    private var about: AboutModel { store.about }
    private static let repo = URL(string: "https://github.com/\(AboutModel.repo)")!

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xxl) {
            Bezel {
                VStack(alignment: .leading, spacing: Space.l) {
                    HStack(alignment: .center, spacing: Space.xl) {
                        Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: Size.aboutIcon, height: Size.aboutIcon)
                        VStack(alignment: .leading, spacing: Space.xs) {
                            Text("Run.dev").font(.house.header).foregroundStyle(Theme.textPrimary)
                            Text("Version \(AboutModel.version)").font(.house.mono).foregroundStyle(Theme.textSecondary).textSelection(.enabled)
                                .probeText("version-line", about.versionLine)
                            Text(standingText).font(.house.meta).foregroundStyle(standingColor).paragraph()
                        }
                        Spacer()
                    }
                    if let note = updateNote { Text(note).font(.house.meta).foregroundStyle(Theme.warn).paragraph() }
                    if let log = about.updateLog { Text(log).font(.house.meta).foregroundStyle(Theme.textSecondary).paragraph() }
                    HStack(spacing: Space.m) {
                        if about.updateOffered {
                            PillButton(title: about.updating ? "Updating..." : "Update to \(about.latest ?? "")", symbol: "arrow.down.circle",
                                       disabled: about.updating) { about.installUpdate() }
                                .probe("update")
                        }
                        AsyncPillButton(title: "Check again", symbol: "arrow.clockwise", prominent: false,
                                        disabled: about.checking, id: "check-update", action: store.pressCheckUpdate())
                            .probe("check-update")
                    }
                }
                .padding(Space.xl)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            SettingsCard(title: "Why it exists") {
                Text("""
                    Every project needs its services started, its ports remembered and its domains pointed somewhere. \
                    Run.dev keeps all of them in one place: each service on a real HTTPS .local domain, started and \
                    watched from the menu bar or the terminal, with deploys one press away. It runs on this Mac only.
                    """)
                    .font(.house.body).foregroundStyle(Theme.textSecondary).paragraph()
            }
            SettingsCard(title: "Made by Daniel Tamas", detail: "Open source under the MIT license.") {
                HStack(spacing: Space.m) {
                    LinkChip(title: "Repository", url: Self.repo)
                    LinkChip(title: "Report an issue", url: Self.repo.appendingPathComponent("issues"))
                    LinkChip(title: "getrun.dev", url: URL(string: "https://getrun.dev")!)
                }
            }
        }
    }

    private var standingText: String {
        if about.checking { return "Checking for updates..." }
        guard let latest = about.latest else { return "Could not reach GitHub for the latest release." }
        switch about.standing {
        case "behind": return "Run.dev \(latest) is available."
        case "latest": return "This is the latest release."
        default: return "Could not compare this build with \(latest)."
        }
    }

    private var standingColor: Color { about.standing == "behind" ? Theme.accent : Theme.textTertiary }

    /// Why Update is not offered although a newer release exists.
    private var updateNote: String? {
        guard about.standing == "behind", !about.updateOffered else { return nil }
        return "This copy is not in Applications, so it cannot update itself. Run brew upgrade --cask rundev, or install the new version from the release page."
    }
}
