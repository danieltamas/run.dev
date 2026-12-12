import MacKit
import SwiftUI

/// A service (one URL, one repo): status, name and domain, its stats while it runs, its menu, and under it what
/// its last press did: a deploy's progress and outcome, or why a start or a deploy was refused.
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
                            .truncationMode(.middle)
                            .probeText("service-name", service.name, row: service.row)
                        // Shown from the press until the daemon reports the new state, so a start never looks ignored.
                        if ["starting", "stopping", "restarting"].contains(service.status) {
                            Text("\(service.status)...").font(.house.meta).foregroundStyle(Theme.warn).lineLimit(1).fixedSize()
                        }
                    }
                    // A service is often named after its domain; then the name alone says it, once.
                    if !service.domain.isEmpty, service.domain != service.name {
                        LinkButton(title: service.domain) { store.openDomain(service.domain) }
                            .lineLimit(1)
                            .probeText("service-domain", service.domain, row: service.row)
                    }
                }
                .layoutPriority(1)
                Spacer(minLength: Space.xs)
                if service.isUp {
                    ServiceStats(store: store, service: service)
                }
                ActionsMenu(store: store, id: service.row, help: "Actions for \(service.name)") { entries }
                    .probe("actions", row: service.row)
            }
            if let reason = service.reason, !reason.isEmpty, service.status == "crashed" {
                Text(reason).font(.house.meta).foregroundStyle(Theme.crit).lineLimit(Size.clampLines)
                    .probeText("service-reason", reason, row: service.row)
            }
            DeployStatus(store: store, service: service)
        }
    }

    /// Every action of the URL, each with its own icon colour: green starts, red stops, accent ships.
    private var entries: [MenuEntry] {
        var list: [MenuEntry] = []
        if service.isUp {
            list.append(MenuEntry(title: "Stop", symbol: "stop.fill", tint: Theme.crit) { store.launch(store.press("stop", service)) })
        } else {
            list.append(MenuEntry(title: "Start", symbol: "play.fill", tint: Theme.ok) { store.launch(store.press("start", service)) })
        }
        list.append(MenuEntry(title: "Restart", symbol: "arrow.clockwise", tint: Theme.warn) { store.launch(store.press("restart", service)) })
        list.append(.divider("run"))
        if service.isUp, !service.domain.isEmpty {
            list.append(MenuEntry(title: "Open \(service.domain)", symbol: "safari", tint: Theme.accent) { store.openDomain(service.domain) })
        }
        list.append(MenuEntry(title: "Show logs", symbol: "text.alignleft", tint: Theme.textSecondary) { store.showLogs(service) })
        list.append(MenuEntry(title: "Open shell", symbol: "terminal", tint: Theme.ok) { store.openShell(service) })
        list.append(MenuEntry(title: "Diagnose", symbol: "stethoscope", tint: Theme.warn) { store.launch(store.pressDiagnose(service)) })
        list.append(.divider("deploy"))
        if service.deployable {
            let running = service.deploy?.state == "running"
            list.append(MenuEntry(title: running ? "Deploying..." : "Deploy", symbol: "arrow.up.circle.fill", tint: Theme.accent,
                                  disabled: running) { store.launch(store.pressDeploy(service.id)) })
        }
        list.append(MenuEntry(title: service.deployable ? "Edit deploy steps" : "Add deploy steps", symbol: "slider.horizontal.3",
                              tint: Theme.textSecondary) {
            store.editDeployInSettings(service)
            AppLifecycle.activate()
            openSettings()
        })
        return list
    }
}

/// CPU, memory and port of a running service, each behind a small icon on one line.
/// Its own view reading `store.metrics`, so a figure change redraws only these three numbers.
struct ServiceStats: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        // The demo state carries its figures on the service; a live one gets them from the resources stream.
        let metric = store.metrics[service.id] ?? Metric(cpuPermille: service.cpuPermille, rssBytes: service.rssBytes)
        HStack(spacing: Space.m) {
            stat("cpu", Format.cpu(metric.cpuPermille), tint: Theme.accent, help: "CPU")
            stat("memorychip", Format.ram(metric.rssBytes), tint: Theme.ok, help: "Memory")
            if service.port > 0 { stat("point.3.connected.trianglepath.dotted", ":\(service.port)", tint: Theme.warn, help: "Port") }
        }
        .fixedSize()
    }

    private func stat(_ symbol: String, _ value: String, tint: Color, help: String) -> some View {
        HStack(spacing: Space.xxs + 1) {
            Image(systemName: symbol).font(.house.eyebrow).foregroundStyle(tint)
            Text(value).font(.house.badge).monospacedDigit().foregroundStyle(Theme.textSecondary)
        }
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
            ActionsMenu(store: store, id: project.row, help: "Actions for \(project.name)") {
                var list: [MenuEntry] = []
                if up < project.services.count {
                    list.append(MenuEntry(title: "Start all", symbol: "play.fill", tint: Theme.ok) {
                        store.launch(store.pressProject("start_project", project.name))
                    })
                }
                if up > 0 {
                    list.append(MenuEntry(title: "Stop all", symbol: "stop.fill", tint: Theme.crit) {
                        store.launch(store.pressProject("stop_project", project.name))
                    })
                }
                return list
            }
            .probe("project-actions", row: project.row)
        }
        .padding(.top, Space.s)
    }
}

/// Under a URL: the confirm step of a deploy, its progress while it runs, how it ended, or why a press was refused.
struct DeployStatus: View {
    let store: AppStore
    let service: ServiceItem
    @Environment(\.demoNow) private var demoNow

    var body: some View {
        let deploy = service.deploy
        if deploy?.state == "running" {
            card(tint: Theme.accent) {
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    HStack(spacing: Space.s) {
                        Image(systemName: "arrow.up.circle.fill").foregroundStyle(Theme.accent)
                        Text("Deploying").font(.house.metaStrong).foregroundStyle(Theme.textPrimary)
                        Spacer(minLength: Space.xs)
                        Text(Self.elapsed(from: deploy?.startedMs, now: demoNow ?? context.date)).font(.house.badge).monospacedDigit()
                            .foregroundStyle(Theme.textTertiary)
                    }
                }
                ProgressView().progressViewStyle(.linear).tint(Theme.accent).controlSize(.small)
                if let line = store.deployLog(service.id).last {
                    Text(line.text).font(.house.mono).foregroundStyle(Theme.textSecondary).lineLimit(1).truncationMode(.middle)
                }
            }
            .probeText("deploy-progress", service.id, row: service.row)
        } else if store.deployTitle(service) != "Deploy" {
            HStack(spacing: Space.s) {
                AsyncPillButton(title: store.deployTitle(service), runningTitle: "Deploying...", symbol: "arrow.up",
                                disabled: false, id: "deploy:\(service.id)", action: store.pressDeploy(service.id))
                    .probe("deploy", row: service.row)
                Button("Cancel") { store.cancelDeploy(service.id) }
                    .buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
            }
        } else if let note = store.rowNotes[service.id] {
            card(tint: Theme.crit) {
                header(symbol: "exclamationmark.triangle.fill", title: "Not done", tint: Theme.crit) { store.rowNotes[service.id] = nil }
                Text(note).font(.house.meta).foregroundStyle(Theme.textSecondary).lineLimit(6).textSelection(.enabled)
                    .probeText("row-note", note, row: service.row)
            }
        } else if store.deployWatch.contains(service.id), let deploy, deploy.state != "running" {
            let ok = deploy.state != "failed"
            card(tint: ok ? Theme.ok : Theme.crit) {
                header(symbol: ok ? "checkmark.circle.fill" : "xmark.octagon.fill",
                       title: ok ? "Deployed \(Format.deployWhen(deploy))" : "Deploy failed",
                       tint: ok ? Theme.ok : Theme.crit) { store.deployWatch.remove(service.id) }
                if let reason = deploy.reason, !reason.isEmpty {
                    Text(reason).font(.house.meta).foregroundStyle(Theme.textSecondary).lineLimit(6).textSelection(.enabled)
                }
            }
            .probeText("deploy-outcome", deploy.state, row: service.row)
        }
    }

    private func header(symbol: String, title: String, tint: Color, dismiss: @escaping () -> Void) -> some View {
        HStack(spacing: Space.s) {
            Image(systemName: symbol).foregroundStyle(tint)
            Text(title).font(.house.metaStrong).foregroundStyle(Theme.textPrimary).lineLimit(1)
            Spacer(minLength: Space.xs)
            Button(action: dismiss) { Image(systemName: "xmark").font(.house.eyebrow).foregroundStyle(Theme.textTertiary) }
                .buttonStyle(.plain).help("Dismiss")
        }
    }

    private func card<Content: View>(tint: Color, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) { content() }
            .padding(Space.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: Radius.row, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.row, style: .continuous).strokeBorder(tint.opacity(0.28), lineWidth: 0.5))
            .padding(.leading, Space.l)
    }

    static func elapsed(from startedMs: Int?, now: Date) -> String {
        guard let startedMs else { return "" }
        let seconds = max(0, Int(now.timeIntervalSince1970) - startedMs / 1000)
        return String(format: "%d:%02d", seconds / 60, seconds % 60)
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
