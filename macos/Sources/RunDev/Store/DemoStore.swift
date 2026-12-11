// Fixed demo states for the renders: no daemon, no clock, the same bytes every run.
import Foundation

enum DemoState { case normal, empty, waiting, stress }

@MainActor
enum DemoStore {
    static let now = Date(timeIntervalSince1970: 1_765_000_000)

    static func make(_ state: DemoState) -> AppStore {
        let store = AppStore(demo: true)
        store.lastPoll = now
        store.starred = false
        store.proxyLine = AppStore.describe(nil)
        switch state {
        case .waiting:
            store.waiting = true
        case .empty:
            store.waiting = false
        case .normal:
            store.waiting = false
            store.projects = [project("harbor", "harbor.local", deploy: true), project("lumen", "lumen.local", deploy: false)]
            store.projects[0].services[1].status = "crashed"
            store.projects[0].services[1].reason = "Error: listen EADDRINUSE: address already in use :::5173"
            // A crashed service has no process to measure.
            store.projects[0].services[1].cpuPermille = 0
            store.projects[0].services[1].rssBytes = 0
            store.projects[0].services[0].deploy = DeployItem(state: "succeeded", startedMs: Int(now.timeIntervalSince1970 * 1000), durationMs: 41_000)
            store.logs = logs("harbor/api")
        case .stress:
            store.waiting = false
            let name = String(repeating: "longprojectname", count: 4).prefix(48)
            let domain = String(String(repeating: "verylongsubdomainpart.", count: 4).prefix(54)) + ".local"
            let reason = String(repeating: "the service exited before it bound its port because ", count: 3).prefix(120)
            var item = project(String(name), domain, deploy: true)
            for index in item.services.indices {
                item.services[index].domain = String(domain.prefix(60))
                item.services[index].status = "crashed"
                item.services[index].reason = String(reason)
            }
            item.services[0].deploy = DeployItem(state: "failed", reason: String(reason))
            store.projects = [item]
            store.logs = logs("\(name)/api").map { var line = $0; line.text = String(reason); return line }
        }
        return store
    }

    private static func project(_ name: String, _ domain: String, deploy: Bool) -> ProjectItem {
        var config = EditableProject()
        config.name = name
        config.domain = domain
        config.services = [
            EditableProject.Service(key: "api", path: "/Users/you/code/\(name)/api", command: "npm run dev", port: "4000",
                                    subdomain: "api", env: "NODE_ENV=development", nodeVersion: "20"),
            EditableProject.Service(key: "web", path: "/Users/you/code/\(name)/web", command: "npm run dev", port: "5173", subdomain: ""),
        ]
        if deploy {
            config.services[0].deploy = EditableProject.Deploy(steps: [EditableProject.Step(index: 0, argv: "./deploy.sh production", timeout: "600")])
        }
        let services = config.services.map { service in
            ServiceItem(project: name, name: service.key, status: "running", port: Int(service.port) ?? 0,
                        domain: service.subdomain.isEmpty ? domain : "\(service.subdomain).\(domain)",
                        cpuPermille: 23, rssBytes: 182_000_000, deployable: service.deploy != nil)
        }
        return ProjectItem(name: name, domain: domain, revision: "sha256:0000000000000000", config: config, services: services)
    }

    private static func logs(_ source: String) -> [LogItem] {
        let base = Int(now.timeIntervalSince1970 * 1000)
        return [
            LogItem(id: 1, source: "service:\(source)", tsMs: base, stream: "stdout", text: "ready in 412 ms"),
            LogItem(id: 2, source: "service:\(source)", tsMs: base + 900, stream: "stdout", text: "GET /health 200 2 ms"),
            LogItem(id: 3, source: "service:\(source)", tsMs: base + 1800, stream: "stderr", text: "warning: slow query (310 ms)"),
        ]
    }
}
