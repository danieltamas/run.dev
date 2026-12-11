import MacKit
import SwiftUI

/// A service (one URL, one repo): status, name and domain, its stats while it runs, and one menu with every action,
/// its deploy included.
struct ServiceRow: View {
    let store: AppStore
    let service: ServiceItem
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                PulseDot(color: Format.color(service.status), live: service.isUp)
                VStack(alignment: .leading, spacing: Space.xxs) {
                    HStack(spacing: Space.xs) {
                        Text(service.name).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
                            .probeText("service-name", service.name, row: service.row)
                        // Shown from the press until the daemon reports the new state, so a start never looks ignored.
                        if ["starting", "stopping", "restarting"].contains(service.status) {
                            Text("\(service.status)...").font(.house.meta).foregroundStyle(Theme.warn).lineLimit(1).fixedSize()
                        }
                        if service.deploy?.state == "running" {
                            Label("deploying...", systemImage: "arrow.up.circle").font(.house.meta)
                                .foregroundStyle(Theme.accent).lineLimit(1).fixedSize()
                                .probeText("service-deploying", service.name, row: service.row)
                        }
                    }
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
                    Divider()
                    if service.deployable {
                        Button(service.deploy?.state == "running" ? "Deploying..." : "Deploy", systemImage: "arrow.up.circle") {
                            Task { await store.deployPress(service.id) }
                        }
                        .disabled(service.deploy?.state == "running")
                    }
                    Button(service.deployable ? "Edit deploy steps" : "Add deploy steps", systemImage: "slider.horizontal.3") {
                        store.editDeployInSettings(service)
                        AppLifecycle.activate()
                        openSettings()
                    }
                }
                .probe("actions", row: service.row)
            }
            if let reason = service.reason, !reason.isEmpty, service.status == "crashed" {
                Text(reason).font(.house.meta).foregroundStyle(Theme.crit).lineLimit(Size.clampLines)
                    .probeText("service-reason", reason, row: service.row)
            }
            DeployConfirm(store: store, service: service)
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

/// A project's heading in the Services tab: its name, how many of its URLs run, and its menu. A project is only
/// the group of URLs one company runs; deploys belong to each URL, in that URL's own menu.
struct ProjectHeading: View {
    let store: AppStore
    let project: ProjectItem

    var body: some View {
        let up = project.services.filter(\.isUp).count
        HStack(spacing: Space.s) {
            Eyebrow(text: project.name)
                .probeText("project-heading", project.name, row: project.row)
            Text("\(up)/\(project.services.count) up").font(.house.badge)
                .foregroundStyle(up > 0 ? Theme.ok : Theme.textTertiary)
            let deploying = project.services.filter { $0.deploy?.state == "running" }.count
            if deploying > 0 {
                Label("\(deploying) deploying", systemImage: "arrow.up.circle").font(.house.badge)
                    .foregroundStyle(Theme.accent).lineLimit(1).fixedSize()
            }
            Spacer(minLength: Space.xs)
            ActionsMenu(help: "Actions for \(project.name)") {
                if up < project.services.count {
                    Button("Start all", systemImage: "play.fill") { Task { await store.projectAction("start_project", project.name) } }
                }
                if up > 0 {
                    Button("Stop all", systemImage: "stop.fill") { Task { await store.projectAction("stop_project", project.name) } }
                }
            }
            .probe("project-actions", row: project.row)
        }
        .padding(.top, Space.s)
    }
}

/// After the first Deploy of a URL, what ships and the button that starts it; a second press confirms.
struct DeployConfirm: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        if store.deployTitle(service) != "Deploy", service.deploy?.state != "running" {
            HStack(spacing: Space.s) {
                AsyncPillButton(title: store.deployTitle(service), runningTitle: "Deploying...", symbol: "arrow.up",
                                disabled: false, id: "deploy:\(service.id)", action: store.pressDeploy(service.id))
                    .probe("deploy", row: service.row)
                Button("Cancel") { store.cancelDeploy(service.id) }
                    .buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
            }
        }
    }
}

/// One deploy run of a URL: how it ended, when, how long, why it failed; the live log while it runs.
struct DeployRunRow: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        let deploy = service.deploy
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                VStack(alignment: .leading, spacing: 0) {
                    Text(service.name).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
                        .probeText("service-name", service.name, row: service.row)
                    Text(service.project).font(.house.meta).foregroundStyle(Theme.textTertiary).lineLimit(1)
                }
                Chip(text: deploy?.state ?? "", color: Format.color(deploy?.state ?? ""))
                Spacer(minLength: Space.xs)
                Text(Format.deployWhen(deploy)).font(.house.badge).foregroundStyle(Theme.textTertiary).lineLimit(1).fixedSize()
            }
            if let reason = deploy?.reason, !reason.isEmpty {
                Text(reason).font(.house.meta).foregroundStyle(deploy?.state == "failed" ? Theme.crit : Theme.textSecondary)
                    .lineLimit(Size.clampLines)
                    .probeText("deploy-reason", reason, row: service.row)
            }
            if deploy?.state == "running" {
                ForEach(store.deployLog(service.id)) { line in
                    Text(line.text).font(.house.mono).foregroundStyle(Theme.textTertiary).lineLimit(1)
                }
            }
        }
    }
}
