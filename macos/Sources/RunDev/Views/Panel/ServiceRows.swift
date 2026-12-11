import MacKit
import SwiftUI

/// A service: status, name and domain, its stats while it runs, and one menu with every action.
struct ServiceRow: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                PulseDot(color: Format.color(service.status), live: service.isUp)
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(service.name).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
                        .probeText("service-name", service.name, row: service.row)
                    // A service is often named after its domain; then the name alone says it, once.
                    if !service.domain.isEmpty, service.domain != service.name {
                        LinkButton(title: service.domain) { store.openDomain(service.domain) }
                            .lineLimit(1)
                            .probeText("service-domain", service.domain, row: service.row)
                    }
                }
                Spacer(minLength: Space.xs)
                if service.isUp {
                    ServiceStats(store: store, service: service)
                }
                ActionsMenu(help: "Actions for \(service.name)") {
                    if service.isUp {
                        Button("Stop", systemImage: "stop.fill") { Task { await store.serviceAction("stop", service) } }
                    } else {
                        Button("Start", systemImage: "play.fill") { Task { await store.serviceAction("start", service) } }
                    }
                    Button("Restart", systemImage: "arrow.clockwise") { Task { await store.serviceAction("restart", service) } }
                    Divider()
                    if service.isUp, !service.domain.isEmpty {
                        Button("Open \(service.domain)", systemImage: "safari") { store.openDomain(service.domain) }
                    }
                    Button("Show logs", systemImage: "text.alignleft") { store.showLogs(service) }
                    Button("Open a shell with its env", systemImage: "terminal") { store.openShell(service) }
                    Button("Diagnose", systemImage: "stethoscope") { Task { await store.diagnose(service) } }
                }
                .probe("actions", row: service.row)
            }
            if let reason = service.reason, !reason.isEmpty, service.status == "crashed" {
                Text(reason).font(.house.meta).foregroundStyle(Theme.crit).lineLimit(Size.clampLines)
                    .probeText("service-reason", reason, row: service.row)
            }
        }
    }
}

/// CPU, memory and port of a running service, in the room the four action buttons used to take.
/// Its own view reading `store.metrics`, so a figure change redraws only these three numbers.
struct ServiceStats: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        // The demo state carries its figures on the service; a live one gets them from the resources stream.
        let metric = store.metrics[service.id] ?? Metric(cpuPermille: service.cpuPermille, rssBytes: service.rssBytes)
        HStack(spacing: Space.m) {
            stat("cpu", Format.cpu(metric.cpuPermille))
            stat("mem", Format.ram(metric.rssBytes))
            if service.port > 0 { stat("port", ":\(service.port)") }
        }
        .fixedSize()
    }

    private func stat(_ label: String, _ value: String) -> some View {
        VStack(alignment: .trailing, spacing: 0) {
            Text(value).font(.house.badge).monospacedDigit().foregroundStyle(Theme.textSecondary)
            Text(label).font(.house.meta).foregroundStyle(Theme.textTertiary)
        }
    }
}

/// The one actions button on a row: a 28 pt disc like `IconButton`, opening a menu.
struct ActionsMenu<Content: View>: View {
    let help: String
    @ViewBuilder let content: Content
    @State private var hovering = false

    var body: some View {
        Menu { content } label: {
            Image(systemName: "ellipsis")
                .font(.system(size: Size.iconButton * 0.46, weight: .semibold))
                .foregroundStyle(hovering ? Theme.textPrimary : Theme.textSecondary)
                .frame(width: Size.iconButton, height: Size.iconButton)
                .background(Theme.wash.opacity(hovering ? 0.10 : 0.05), in: Circle())
                .overlay(Circle().strokeBorder(Theme.hairline, lineWidth: 0.5))
                .contentShape(Circle())
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .onHover { hovering = $0 }
        .help(help)
    }
}

/// A project's heading in the Services tab: its name, how many of its services run, and its menu (deploy, edit).
/// After the first Deploy, the confirm pill shows what ships; a second press starts it.
struct ProjectHeading: View {
    let store: AppStore
    let project: ProjectItem
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        let up = project.services.filter(\.isUp).count
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                Eyebrow(text: project.name)
                    .probeText("project-heading", project.name, row: project.row)
                Text("\(up)/\(project.services.count) up").font(.house.badge)
                    .foregroundStyle(up > 0 ? Theme.ok : Theme.textTertiary)
                Spacer(minLength: Space.xs)
                ActionsMenu(help: "Actions for \(project.name)") {
                    if project.config.hasDeploy {
                        Button(project.deploy?.state == "running" ? "Deploying..." : "Deploy", systemImage: "arrow.up.circle") {
                            Task { await store.deployPress(project.name) }
                        }
                        .disabled(project.deploy?.state == "running")
                    }
                    Button(project.config.hasDeploy ? "Edit deploy steps" : "Add deploy steps", systemImage: "slider.horizontal.3") {
                        store.editDeployInSettings(project.name)
                        AppLifecycle.activate()
                        openSettings()
                    }
                }
                .probe("project-actions", row: project.row)
            }
            if store.deployTitle(project) != "Deploy", project.deploy?.state != "running" {
                HStack(spacing: Space.s) {
                    AsyncPillButton(title: store.deployTitle(project), runningTitle: "Deploying...", symbol: "arrow.up",
                                    disabled: false, id: "deploy:\(project.name)", action: store.pressDeploy(project.name))
                        .probe("deploy", row: project.row)
                    Button("Cancel") { store.cancelDeploy(project.name) }
                        .buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
                }
            }
        }
        .padding(.top, Space.s)
    }
}

/// One deploy run: the project, how it ended, when, how long, why it failed; the live log while it runs.
struct DeployRunRow: View {
    let store: AppStore
    let project: ProjectItem

    var body: some View {
        let deploy = project.deploy
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                Text(project.name).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
                    .probeText("project-name", project.name, row: project.row)
                Chip(text: deploy?.state ?? "", color: Format.color(deploy?.state ?? ""))
                Spacer(minLength: Space.xs)
                Text(Format.deployWhen(deploy)).font(.house.badge).foregroundStyle(Theme.textTertiary).lineLimit(1).fixedSize()
            }
            if let reason = deploy?.reason, !reason.isEmpty {
                Text(reason).font(.house.meta).foregroundStyle(deploy?.state == "failed" ? Theme.crit : Theme.textSecondary)
                    .lineLimit(Size.clampLines)
                    .probeText("deploy-reason", reason, row: project.row)
            }
            if deploy?.state == "running" {
                ForEach(store.deployLog(project.name)) { line in
                    Text(line.text).font(.house.mono).foregroundStyle(Theme.textTertiary).lineLimit(1)
                }
            }
        }
    }
}
