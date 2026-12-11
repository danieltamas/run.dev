// What each tab lists after search and filter, and the panel's summary lines.
import Foundation

extension AppStore {
    var filters: [String] {
        switch tab {
        case .services: ["all", "up", "down"]
        case .domains: ["all", "live"]
        case .deploys: ["all", "failed"]
        case .logs: ["all", "errors"]
        }
    }

    var visibleServices: [ServiceItem] {
        services.filter { service in
            let wanted = switch filter {
            case "up": service.isUp
            case "down": !service.isUp
            default: true
            }
            if let focus = serviceFocus { return service.id == focus }
            return wanted && (matches(service.name) || matches(service.project) || matches(service.domain))
        }
    }

    /// The visible services under their project, as the terminal dashboard groups them.
    var groupedServices: [ServiceEntry] {
        let visible = Dictionary(grouping: visibleServices, by: \.project)
        return projects.flatMap { project -> [ServiceEntry] in
            guard let shown = visible[project.name] else { return [] }
            let heading = ServiceEntry.project(name: project.name, up: project.services.filter(\.isUp).count, total: project.services.count)
            return [heading] + shown.map(ServiceEntry.service)
        }
    }

    var visibleDomains: [ServiceItem] {
        services.filter { !$0.domain.isEmpty && (filter != "live" || $0.isUp) && matches($0.domain) }
    }

    var visibleDeployProjects: [ProjectItem] {
        projects.filter { project in
            project.config.hasDeploy && (filter != "failed" || project.deploy?.state == "failed") && matches(project.name)
        }
    }

    var visibleLogs: [LogItem] {
        logs.reversed().filter { line in
            (filter != "errors" || line.stream == "stderr") && (matches(line.text) || matches(line.source))
        }
    }

    var deploysToday: Int {
        // The demo state has its own clock, so renders count its deploy and never change at midnight.
        let start = Calendar.current.startOfDay(for: demo ? DemoStore.now : Date()).timeIntervalSince1970 * 1000
        return projects.reduce(0) { total, project in
            guard let deploy = project.deploy, Double(deploy.startedMs ?? 0) >= start else { return total }
            return total + (deploy.countToday ?? 1)
        }
    }

    func pressRefresh() -> () async -> Void {
        { [weak self] in
            guard let self, !self.demo, let message = try? await self.request(["type": "get_snapshot"]) else { return }
            self.apply(message)
        }
    }

    /// The service a project row's deploy belongs to, for the live log on expand.
    func deployLog(_ project: String) -> [LogItem] {
        logs.filter { $0.source == "deploy:\(project)" }.suffix(8)
    }
}
