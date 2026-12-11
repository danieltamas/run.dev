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
            return [ServiceEntry.project(project)] + shown.map(ServiceEntry.service)
        }
    }

    var visibleDomains: [ServiceItem] {
        services.filter { !$0.domain.isEmpty && (filter != "live" || $0.isUp) && matches($0.domain) }
    }

    /// The Deploys tab records runs: each URL's last deploy, newest first. Starting one is in that URL's menu.
    var visibleDeployServices: [ServiceItem] {
        services.filter { service in
            service.deploy?.startedMs != nil && (filter != "failed" || service.deploy?.state == "failed")
                && (matches(service.name) || matches(service.project))
        }
        .sorted { ($0.deploy?.startedMs ?? 0) > ($1.deploy?.startedMs ?? 0) }
    }

    var visibleLogs: [LogItem] {
        logs.reversed().filter { line in
            !line.text.trimmingCharacters(in: .whitespaces).isEmpty && (logFocus == nil || line.source == logFocus)
                && (filter != "errors" || line.stream == "stderr") && (matches(line.text) || matches(line.source))
        }
    }

    /// The visible lines, newest first, with each run of lines from one source under one heading: a dev server's
    /// start banner reads as one block, not ten rows that repeat the same source and second.
    /// Rebuilt only when the logs, the filter, the search or the focus change; a redraw for anything else reuses it.
    var visibleLogGroups: [LogGroup] {
        let key = "\(logRevision)|\(filter)|\(search)|\(logFocus ?? "")"
        if let cache = logGroupCache, cache.key == key { return cache.groups }
        var groups: [LogGroup] = []
        for line in visibleLogs {
            if let last = groups.indices.last, groups[last].source == line.source {
                groups[last].lines.append(line)
            } else {
                groups.append(LogGroup(source: line.source, lines: [line]))
            }
        }
        // Lines were collected newest first; each group reads oldest first.
        for index in groups.indices { groups[index].lines.reverse() }
        logGroupCache = (key, groups)
        return groups
    }

    var deploysToday: Int {
        // The demo state has its own clock, so renders count its deploy and never change at midnight.
        let start = Calendar.current.startOfDay(for: demo ? DemoStore.now : Date()).timeIntervalSince1970 * 1000
        return services.reduce(0) { total, service in
            guard let deploy = service.deploy, Double(deploy.startedMs ?? 0) >= start else { return total }
            return total + (deploy.countToday ?? 1)
        }
    }

    func pressRefresh() -> () async -> Void {
        { [weak self] in
            guard let self, !self.demo, let message = try? await self.request(["type": "get_snapshot"]) else { return }
            self.apply(message)
        }
    }

    /// The last lines of a URL's running deploy.
    func deployLog(_ serviceID: String) -> [LogItem] {
        logs.filter { $0.source == "deploy:\(serviceID)" }.suffix(8)
    }
}
