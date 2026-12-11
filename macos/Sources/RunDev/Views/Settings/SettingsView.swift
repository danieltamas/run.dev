import MacKit
import SwiftUI

enum SettingsPane: String, CaseIterable, Identifiable {
    case general, projects, deploy, proxy, cloak, notifications, agentAccess = "agent-access", moreApps = "more-apps", about
    var id: String { rawValue }
    var title: String {
        switch self {
        case .general: "General"
        case .projects: "Projects"
        case .deploy: "Deploy"
        case .proxy: "Proxy and HTTPS"
        case .cloak: "Cloak"
        case .notifications: "Notifications"
        case .agentAccess: "Agent access"
        case .moreApps: "More apps"
        case .about: "About"
        }
    }
    var symbol: String {
        switch self {
        case .general: "gearshape"
        case .projects: "folder"
        case .deploy: "arrow.up.circle"
        case .proxy: "lock.shield"
        case .cloak: "key"
        case .notifications: "bell"
        case .agentAccess: "cpu"
        case .moreApps: "square.grid.2x2"
        case .about: "info.circle"
        }
    }
    var tint: PaneTint {
        switch self {
        case .general, .about: .quiet
        case .projects, .deploy: .accent
        case .proxy, .cloak: .good
        case .notifications: .caution
        case .agentAccess, .moreApps: .cool
        }
    }
}

/// Settings: a sidebar of panes and the pane, at 760 x 540 or larger. Sheets open over it.
struct SettingsView: View {
    @Bindable var store: AppStore

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                ForEach(SettingsPane.allCases) { pane in
                    SidebarRow(title: pane.title, symbol: pane.symbol, tint: pane.tint, selected: store.settingsPane == pane.rawValue) {
                        store.settingsPane = pane.rawValue
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(Space.l)
            .frame(width: Size.settingsSidebar)
            ScrollView(.vertical) {
                SettingsPaneView(store: store, pane: SettingsPane(rawValue: store.settingsPane) ?? .general)
                    .padding(Space.xl)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .frame(minWidth: Size.settingsMin.width, minHeight: Size.settingsMin.height)
        .background(Backdrop())
        .environment(\.inFlight, store.inFlight)
        .houseSheet(item: $store.openSheet, title: { store.sheetTitle($0) }, detail: { store.sheetDetail($0) },
                    footer: { _ in store.sheetFooter }) { _ in SheetBody(store: store) }
    }
}

struct SettingsPaneView: View {
    let store: AppStore
    let pane: SettingsPane

    var body: some View {
        VStack(alignment: .leading, spacing: Space.l) {
            switch pane {
            case .general: GeneralPane(store: store)
            case .projects: ProjectsPane(store: store)
            case .deploy: DeployPane(store: store)
            case .proxy: ProxyPane(store: store)
            case .cloak: CloakPane(store: store)
            case .notifications: NotificationsPane(store: store)
            case .agentAccess: AgentAccessPane()
            case .moreApps: MoreAppsPane(store: store)
            case .about: AboutPane(store: store)
            }
        }
    }
}
