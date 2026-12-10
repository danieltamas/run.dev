import MacKit
import SwiftUI

/// A service: status, name and domain, CPU and RAM, then start or stop, restart, shell, diagnose.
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
                    LinkButton(title: service.domain.isEmpty ? service.project : service.domain) { store.openDomain(service.domain) }
                        .lineLimit(1)
                        .probeText("service-domain", service.domain, row: service.row)
                }
                Spacer(minLength: Space.xs)
                Text(Format.usage(service))
                    .font(.house.badge).foregroundStyle(Theme.textTertiary).lineLimit(1).fixedSize()
                if service.isUp {
                    AsyncIconButton(symbol: "stop.fill", help: "Stop", id: "stop:\(service.id)", action: store.press("stop", service))
                        .probe("stop", row: service.row)
                } else {
                    AsyncIconButton(symbol: "play.fill", help: "Start", id: "start:\(service.id)", action: store.press("start", service))
                        .probe("start", row: service.row)
                }
                AsyncIconButton(symbol: "arrow.clockwise", help: "Restart", id: "restart:\(service.id)", action: store.press("restart", service))
                    .probe("restart", row: service.row)
                IconButton(symbol: "terminal", help: "Open a shell with this service's env") { store.openShell(service) }
                    .probe("shell", row: service.row)
                AsyncIconButton(symbol: "stethoscope", help: "Diagnose", id: "diagnose:\(service.id)", action: store.pressDiagnose(service))
                    .probe("diagnose", row: service.row)
            }
            if let reason = service.reason, !reason.isEmpty, service.status == "crashed" {
                Text(reason).font(.house.meta).foregroundStyle(Theme.crit).lineLimit(Size.clampLines)
                    .probeText("service-reason", reason, row: service.row)
            }
        }
    }
}

/// A domain: the address (opens in the browser), the service behind it, its status.
struct DomainRow: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        HStack(spacing: Space.s) {
            PulseDot(color: Format.color(service.status), live: service.isUp)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(service.domain).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1).truncationMode(.middle)
                    .probeText("domain", service.domain, row: "domain:\(service.domain)")
                Text("\(service.id) on :\(service.port)").font(.house.meta).foregroundStyle(Theme.textTertiary).lineLimit(1)
                    .probeText("domain-service", service.id, row: "domain:\(service.domain)")
            }
            Spacer(minLength: Space.xs)
            IconButton(symbol: "safari", help: "Open in the browser") { store.openDomain(service.domain) }
                .probe("open", row: "domain:\(service.domain)")
        }
    }
}

/// A project with deploy steps: the last deploy, and the two-press Deploy pill.
struct DeployRow: View {
    let store: AppStore
    let project: ProjectItem
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.s) {
                Text(project.name).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
                    .probeText("project-name", project.name, row: project.row)
                Spacer(minLength: Space.xs)
                Chip(text: project.deploy?.state ?? "never", color: Format.color(project.deploy?.state ?? ""))
                IconButton(symbol: "slider.horizontal.3", help: "Edit deploy steps") {
                    store.editDeployInSettings(project.name)
                    openSettings()
                }
                    .probe("edit", row: project.row)
            }
            if let reason = project.deploy?.reason, !reason.isEmpty {
                Text(reason).font(.house.meta).foregroundStyle(Theme.textSecondary).lineLimit(Size.clampLines)
                    .probeText("deploy-reason", reason, row: project.row)
            }
            AsyncPillButton(title: store.deployTitle(project), runningTitle: "Deploying...", symbol: "arrow.up",
                            disabled: project.deploy?.state == "running", id: "deploy:\(project.name)",
                            action: store.pressDeploy(project.name))
                .probe("deploy", row: project.row)
            if project.deploy?.state == "running" {
                ForEach(store.deployLog(project.name)) { line in
                    Text(line.text).font(.house.mono).foregroundStyle(Theme.textTertiary).lineLimit(1)
                }
            }
        }
    }
}

/// One log line: time, source, text.
struct LogRow: View {
    let line: LogItem

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            HStack(spacing: Space.s) {
                Text(Format.time(line.tsMs)).font(.house.badge).foregroundStyle(Theme.textTertiary)
                Text(line.source).font(.house.badge).foregroundStyle(Theme.textSecondary).lineLimit(1)
                    .probeText("log-source", line.source, row: "log:\(line.id)")
            }
            Text(line.text).font(.house.mono)
                .foregroundStyle(line.stream == "stderr" ? Theme.crit : Theme.textPrimary).lineLimit(Size.clampLines)
                .probeText("log-text", line.text, row: "log:\(line.id)")
        }
    }
}

/// Star on GitHub, poll age, the terminal dashboard, Restart and Quit.
struct PanelFooter: View {
    let store: AppStore

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            RowDivider()
            HStack(spacing: Space.s) {
                if !store.starred {
                    StarOffer(starring: false, help: "Star Run.dev on GitHub") { store.star() }
                }
                RelativeTime(date: store.lastPoll) { "updated \($0)" }
                    .font(.house.meta).foregroundStyle(Theme.textTertiary)
                if store.terminalConnected {
                    Chip(text: "terminal dashboard open", symbol: "terminal", color: Theme.accent)
                }
                Spacer(minLength: Space.xs)
                AppControls(restart: { AppLifecycle.restart() }, quit: { AppLifecycle.quit() })
            }
            Text("Quit leaves services and domains running.").font(.house.meta).foregroundStyle(Theme.textTertiary)
        }
    }
}
