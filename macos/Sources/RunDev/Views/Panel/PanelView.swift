import MacKit
import SwiftUI

/// The menu bar panel: header, bento, tabs with search and filters, the rows, the footer.
struct PanelView: View {
    @Bindable var store: AppStore

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            PanelHeader(store: store)
            if let banner = store.banner {
                StatusLine(text: banner, signal: banner == AppStore.staleBanner ? .warn : .crit)
                    .probeText("banner", banner)
            }
            if let diagnosis = store.diagnosis {
                DiagnosisCard(diagnosis: diagnosis) { store.diagnosis = nil }
            }
            if store.waiting {
                WaitingState(title: store.connectionProblem ?? "Connecting to the rundev daemon")
                    .probeText("waiting", store.connectionProblem ?? "Connecting to the rundev daemon")
                    .frame(maxWidth: .infinity)
            } else {
                PanelBento(store: store)
                TabIsland(tabs: PanelTab.allCases.map { tab in TabItem(id: tab.rawValue, title: tab.title, symbol: tab.symbol, badge: badge(tab)) },
                          selection: Binding(get: { store.tab.rawValue }, set: { store.tab = PanelTab(rawValue: $0) ?? .services }))
                PanelFilters(store: store)
                FittingScroll(limit: Size.panelListLimit) { PanelList(store: store) }
            }
            PanelFooter(store: store)
        }
        .padding(Space.panelInset)
        .frame(width: Size.panelWidth)
        .background(Backdrop())
        .environment(\.inFlight, store.inFlight)
        .environment(\.panelVisible, store.panelOpen || store.demo)
    }

    private func badge(_ tab: PanelTab) -> Int {
        switch tab {
        case .services: store.crashed.count
        case .deploys: store.failedDeploys.count
        default: 0
        }
    }
}

struct PanelHeader: View {
    let store: AppStore
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        HStack(spacing: Space.s) {
            GlyphDisc(symbol: "bolt.horizontal.fill", color: Theme.accent, size: Size.iconButton)
            Text("Run.dev").font(.house.header).foregroundStyle(Theme.textPrimary).lineLimit(1)
            Chip(text: store.health.text, color: Theme.color(for: store.health.signal))
                .probeText("health", store.health.text)
            Spacer(minLength: Space.xs)
            if store.about.updateOffered {
                IconButton(symbol: "arrow.down.circle", help: "Update to \(store.about.latest ?? "")", tint: Theme.accent) {
                    store.about.installUpdate()
                }
                .probe("update")
            }
            AsyncIconButton(symbol: "arrow.clockwise", help: "Refresh", id: "refresh", action: store.pressRefresh())
                .probe("refresh")
            IconButton(symbol: "gearshape", help: "Settings") { AppLifecycle.activate(); openSettings() }
                .probe("settings")
            Chip(text: "\(store.upCount) live", symbol: "dot.radiowaves.left.and.right", color: Theme.ok)
        }
    }
}

struct PanelBento: View {
    let store: AppStore

    var body: some View {
        // Two equal tiles. A crash is already in the header badge and on its row, so no third tile repeats it.
        HStack(spacing: Space.s) {
            BentoTile(eyebrow: "Services up", value: "\(store.upCount)/\(store.services.count)",
                      tint: store.crashed.isEmpty ? Theme.textPrimary : Theme.crit) { EmptyView() }
            BentoTile(eyebrow: "Deploys today", value: "\(store.deploysToday)",
                      tint: store.failedDeploys.isEmpty ? Theme.textPrimary : Theme.crit) { EmptyView() }
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

struct PanelFilters: View {
    @Bindable var store: AppStore

    var body: some View {
        HStack(spacing: Space.s) {
            SearchField(text: $store.search, prompt: "Search \(store.tab.rawValue)")
            ForEach(store.filters, id: \.self) { filter in
                FilterChip(title: filter.capitalized, selected: store.filter == filter) { store.filter = filter }
            }
        }
    }
}

struct PanelList: View {
    let store: AppStore

    var body: some View {
        switch store.tab {
        case .services:
            if store.visibleServices.isEmpty {
                PanelEmpty(symbol: "server.rack", title: "No services", detail: "Add a project in Settings, or run rundev in a project folder.")
            } else {
                RowStack(items: store.groupedServices) { entry in
                    switch entry {
                    case .project(let project): ProjectHeading(store: store, project: project)
                    case .service(let service): ServiceRow(store: store, service: service)
                    }
                } header: { EmptyView() }
            }
        case .domains:
            if store.visibleDomains.isEmpty {
                PanelEmpty(symbol: "globe", title: "No domains", detail: "A running service answers on its domain.")
            } else {
                RowStack(items: store.visibleDomains) { DomainRow(store: store, service: $0) } header: { EmptyView() }
            }
        case .deploys:
            if store.visibleDeployProjects.isEmpty {
                PanelEmpty(symbol: "arrow.up.circle", title: "No deploys yet",
                           detail: "Deploy a project from its menu in the Services tab; each run shows here.")
            } else {
                RowStack(items: store.visibleDeployProjects) { DeployRunRow(store: store, project: $0) } header: { EmptyView() }
            }
        case .logs:
            if store.visibleLogGroups.isEmpty {
                VStack(alignment: .leading, spacing: Space.s) {
                    LogFocusChip(store: store)
                    PanelEmpty(symbol: "text.alignleft", title: "No log lines yet", detail: "Service output shows here as it arrives.")
                }
            } else {
                RowStack(items: store.visibleLogGroups) { LogGroupRow(group: $0, links: store.linkCache) } header: { LogFocusChip(store: store) }
            }
        }
    }
}

struct PanelEmpty: View {
    let symbol: String
    let title: String
    let detail: String

    var body: some View {
        EmptyState(symbol: symbol, title: title, detail: detail)
            .probeText("empty", title)
            .frame(maxWidth: .infinity)
    }
}
