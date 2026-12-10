// `rundev://` links: open a project, a service or a tab. A link only navigates; it never starts, stops or
// deploys anything, whatever words it carries (U11). Unknown links are refused, not guessed.
import AppKit
import Foundation
import MacKit
import SwiftUI

enum Link: Equatable {
    case project(String)
    case service(project: String, service: String)
    case tab(PanelTab)

    /// `rundev://project/<name>`, `rundev://service/<project>/<service>`, `rundev://tab/<services|domains|deploys|logs>`.
    /// Query items (`?action=...`) are ignored.
    init?(_ url: URL) {
        guard url.scheme == "rundev", let host = url.host() else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        switch (host, parts.count) {
        case ("project", 1): self = .project(parts[0])
        case ("service", 2): self = .service(project: parts[0], service: parts[1])
        case ("tab", 1):
            guard let tab = PanelTab(rawValue: parts[0]) else { return nil }
            self = .tab(tab)
        default: return nil
        }
    }

    var json: [String: String] {
        switch self {
        case .project(let name): ["open": "project", "project": name]
        case let .service(project, service): ["open": "service", "project": project, "service": service]
        case .tab(let tab): ["open": "tab", "tab": tab.rawValue]
        }
    }
}

extension AppStore {
    /// Shows what the link names: the Services tab filtered to it, or the tab itself.
    func navigate(_ link: Link) {
        switch link {
        case .project(let name):
            tab = .services
            filter = "all"
            search = name
            serviceFocus = nil
        case let .service(project, service):
            // The full id, so `harbor/api` does not also show `lumen/api` (review C38).
            tab = .services
            filter = "all"
            search = "\(project)/\(service)"
            serviceFocus = "\(project)/\(service)"
        case .tab(let next):
            tab = next
            filter = "all"
            search = ""
            serviceFocus = nil
        }
    }
}

/// Receives `rundev://` links opened while the app runs. With `--panel-open` (`scripts/perf.sh app`), it also shows
/// the panel view in a plain window at launch, so the open panel's cost can be measured without driving the menu bar.
final class LinkDelegate: NSObject, NSApplicationDelegate {
    @MainActor static var store: AppStore?
    @MainActor private static var measuredPanel: NSPanel?

    func applicationDidFinishLaunching(_ notification: Notification) {
        guard CommandLine.arguments.contains("--panel-open") else { return }
        MainActor.assumeIsolated {
            guard let store = Self.store else { return }
            let view = PanelView(store: store)
                .houseScheme()
                .onAppear { store.panelVisible(true) }
                .onDisappear { store.panelVisible(false) }
            let panel = NSPanel(contentViewController: NSHostingController(rootView: view))
            panel.styleMask = [.titled, .nonactivatingPanel]
            panel.orderFrontRegardless()
            Self.measuredPanel = panel
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        MainActor.assumeIsolated {
            for url in urls {
                if let link = Link(url) { Self.store?.navigate(link) }
            }
        }
    }
}
