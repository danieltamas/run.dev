// What the panel and Settings show: plain values mapped from the daemon snapshot (or DemoStore), so a
// view never reads protocol types and a render never needs a daemon.
import Foundation
import RunDevCore

enum PanelTab: String, CaseIterable, Identifiable {
    case services, domains, deploys, logs
    var id: String { rawValue }
    var title: String { rawValue.capitalized }
    var symbol: String {
        switch self {
        case .services: "server.rack"
        case .domains: "globe"
        case .deploys: "arrow.up.circle"
        case .logs: "text.alignleft"
        }
    }
}

/// Prepared log text by line id, filled while the Logs tab draws. Not observed: filling it never triggers a redraw.
/// Lines trimmed from the store's 500 drop out on the next prune.
final class LinkCache {
    private var prepared: [Int: AttributedString] = [:]

    func display(_ line: LogItem) -> AttributedString {
        if let hit = prepared[line.id] { return hit }
        let made = LogItem.linked(line.text)
        prepared[line.id] = made
        return made
    }

    /// Keeps only lines at or after the oldest one the store still holds.
    func prune(keepingFrom oldest: Int) {
        if prepared.count > 600 { prepared = prepared.filter { $0.key >= oldest } }
    }
}

/// A running service's CPU (per mille of one core) and resident memory.
struct Metric: Equatable {
    var cpuPermille: Int
    var rssBytes: Int
}

/// A Diagnose in flight or answered.
struct Diagnosis: Equatable {
    enum Outcome: Equatable { case answer(String), failed(String) }
    let service: String
    var outcome: Outcome?
}

/// Consecutive log lines from one source, oldest first inside the group.
struct LogGroup: Identifiable {
    static let drawnLines = 60
    let source: String
    var lines: [LogItem]
    var id: Int { lines.first?.id ?? 0 }
    /// "DIGITAP/carpathlabs.ro" or "deploy DIGITAP/carpathlabs.ro": the source without its wire prefix.
    var title: String {
        if source.hasPrefix("service:") { return String(source.dropFirst("service:".count)) }
        if source.hasPrefix("deploy:") { return "deploy " + source.dropFirst("deploy:".count) }
        return source
    }
}

/// One row of the Services tab: a project heading or a service under it.
enum ServiceEntry: Identifiable {
    case project(ProjectItem)
    case service(ServiceItem)

    var id: String {
        switch self {
        case .project(let project): project.row
        case .service(let service): service.row
        }
    }
}

struct ServiceItem: Identifiable, Equatable {
    var project: String
    var name: String
    var status: String
    var port: Int
    var domain: String
    var reason: String?
    var cpuPermille: Int = 0
    var rssBytes: Int = 0
    /// The last or running deploy of this URL's repo.
    var deploy: DeployItem? = nil
    /// Deploy steps in its config, or a `deploy.sh` in its folder (the daemon's default then).
    var deployable = false
    var id: String { "\(project)/\(name)" }
    var row: String { "service:\(id)" }
    var isUp: Bool { status == "running" }
}

struct DeployItem: Equatable {
    var state: String
    var startedMs: Int?
    var durationMs: Int?
    var reason: String?
    /// From the daemon; nil in the demo state, where a deploy that started today counts once.
    var countToday: Int? = nil
}

struct ProjectItem: Identifiable, Equatable {
    var name: String
    var domain: String
    var revision: String
    var config: EditableProject
    var services: [ServiceItem]
    var id: String { name }
    var row: String { "project:\(name)" }
}

struct LogItem: Identifiable, Equatable {
    var id: Int
    var source: String
    var tsMs: Int
    var stream: String
    var text: String

    /// The line with every http(s) URL as a link; the rest stays plain text. `LinkCache` calls it once per line,
    /// and only for lines the Logs tab draws: doing it on arrival cost more than it saved (measured 2026-12-11).
    static func linked(_ text: String) -> AttributedString {
        var result = AttributedString(text)
        guard text.contains("http") else { return result }
        for match in text.matches(of: /https?:\/\/[^\s'"<>)\]]+/) {
            guard let url = URL(string: String(match.output)),
                  let lower = AttributedString.Index(match.range.lowerBound, within: result),
                  let upper = AttributedString.Index(match.range.upperBound, within: result) else { continue }
            result[lower..<upper].link = url
        }
        return result
    }
}

/// The project file as Settings edits it. Every key of the YAML schema has a field here.
struct EditableProject: Equatable {
    struct Service: Equatable, Identifiable {
        /// The key the draft service had when the sheet opened. Fields find the service by it, so renaming the
        /// service (editing `key`) keeps every other field bound to it (review C22).
        let uid: String
        var key: String
        var path = ""
        var command = ""
        var port = ""
        var subdomain = ""
        var env = ""
        var nodeVersion = ""
        /// How this URL's repo deploys; nil when it has no deploy steps of its own.
        var deploy: Deploy?
        var id: String { uid }

        init(key: String, path: String = "", command: String = "", port: String = "", subdomain: String = "",
             env: String = "", nodeVersion: String = "", deploy: Deploy? = nil, uid: String? = nil) {
            self.uid = uid ?? key
            self.key = key
            self.path = path
            self.command = command
            self.port = port
            self.subdomain = subdomain
            self.env = env
            self.nodeVersion = nodeVersion
            self.deploy = deploy
        }
    }
    struct Deploy: Equatable {
        var branch = "main"
        var env = "none"
        var steps: [Step] = []

        init(branch: String = "main", env: String = "none", steps: [Step] = []) {
            self.branch = branch
            self.env = env
            self.steps = steps
        }

        init(_ config: DeployConfig) {
            branch = config.branch ?? "main"
            env = config.env ?? "none"
            steps = (config.steps ?? []).enumerated().map { index, step in
                Step(index: index, argv: Argv.join(step.argv ?? []), timeout: String(step.timeout_s ?? 300))
            }
        }

        var json: [String: Any] {
            ["branch": branch, "env": env, "steps": steps.map { step in
                ["argv": Argv.split(step.argv) ?? [], "timeout_s": Int(step.timeout) ?? 300] as [String: Any]
            }]
        }
    }
    struct Step: Equatable, Identifiable {
        var index: Int
        var argv = ""
        var timeout = "300"
        var id: Int { index }
    }

    var name = ""
    var domain = ""
    var services: [Service] = []
    /// Legacy (0.4.0-0.4.5) project-level deploy of a project with several URLs. It cannot say which repo it
    /// ships, so the daemon refuses it; it is saved back unchanged until the user moves it to a URL.
    var legacyDeploy: Deploy?

    init() {}

    init(_ config: ProjectConfig?) {
        name = config?.name ?? ""
        domain = config?.domain ?? ""
        services = (config?.services ?? [:]).sorted { $0.key < $1.key }.map { key, value in
            Service(key: key, path: value.path ?? "", command: value.command ?? "",
                    port: value.port.map(String.init) ?? "", subdomain: value.subdomain ?? "",
                    env: (value.env ?? [:]).sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: "\n"),
                    nodeVersion: value.node_version ?? "", deploy: value.deploy.map(Deploy.init))
        }
        // A single-URL project's legacy block is that URL's deploy, so it moves there on the next save.
        if let legacy = config?.deploy.map(Deploy.init) {
            if services.count == 1, services[0].deploy == nil { services[0].deploy = legacy } else { legacyDeploy = legacy }
        }
    }

    /// The `config` object an `edit` request sends.
    var json: [String: Any] {
        // A project is only the name over its services, so the app never asks for a project domain. The YAML keeps
        // the key: an existing one is saved unchanged; a new project takes its first service's domain.
        let firstDomain = services.first.map { $0.subdomain.contains(".") ? $0.subdomain : $0.key } ?? ""
        var object: [String: Any] = ["name": name, "domain": domain.isEmpty ? firstDomain : domain]
        var services: [String: Any] = [:]
        for service in self.services {
            var entry: [String: Any] = ["path": service.path, "command": service.command,
                                        "port": Int(service.port.trimmingCharacters(in: .whitespaces)) ?? 0, "subdomain": service.subdomain]
            var env: [String: String] = [:]
            // Split at the first "=" only, keeping an empty value: `KEY=` is a deliberate empty override (review C24).
            for line in service.env.split(separator: "\n") {
                guard let equals = line.firstIndex(of: "=") else { continue }
                let key = line[..<equals].trimmingCharacters(in: .whitespaces)
                if !key.isEmpty { env[key] = String(line[line.index(after: equals)...]) }
            }
            entry["env"] = env
            if !service.nodeVersion.isEmpty { entry["node_version"] = service.nodeVersion }
            if let deploy = service.deploy { entry["deploy"] = deploy.json }
            services[service.key] = entry
        }
        object["services"] = services
        if let legacyDeploy { object["deploy"] = legacyDeploy.json }
        return object
    }
}

extension ProjectItem {
    init(_ project: Project) {
        name = project.name ?? ""
        domain = project.domain ?? ""
        revision = project.revision ?? "new"
        let config = EditableProject(project.config)
        self.config = config
        services = (project.services ?? []).map { service in
            let draft = config.services.first { $0.key == service.name }
            let script = (draft?.path ?? "").isEmpty ? nil : ((draft?.path ?? "") as NSString).appendingPathComponent("deploy.sh")
            return ServiceItem(project: project.name ?? "", name: service.name ?? "", status: service.status ?? "stopped",
                               port: service.port ?? 0, domain: service.domain ?? "", reason: service.reason,
                               deploy: service.deploy.map(DeployItem.init),
                               deployable: draft?.deploy != nil || script.map(FileManager.default.fileExists) == true)
        }
    }
}

extension DeployItem {
    init(_ deploy: Deploy) {
        self.init(state: deploy.state ?? "", startedMs: deploy.started_ms, durationMs: deploy.duration_ms,
                  reason: deploy.reason, countToday: deploy.count_today)
    }
}

/// A deploy step's argv as one editable line, without losing argument boundaries (review C23): an argument
/// with a space or a quote is single-quoted on display, and the line is split back like a shell would.
enum Argv {
    static func join(_ argv: [String]) -> String {
        argv.map { arg in
            let plain = !arg.isEmpty && arg.allSatisfy { !$0.isWhitespace && !"'\"\\".contains($0) }
            return plain ? arg : "'" + arg.replacingOccurrences(of: "'", with: "'\\''") + "'"
        }.joined(separator: " ")
    }

    /// Shell word splitting: single quotes are literal, a backslash escapes the next character outside quotes and
    /// only `"`, `\`, `$` and a backquote inside double quotes. An unclosed quote or a trailing backslash gives nil, so
    /// the save is refused instead of changing the arguments (fix review, finding 9).
    static func split(_ line: String) -> [String]? {
        var args: [String] = []
        var current = ""
        var started = false
        var quote: Character?
        var escaped = false
        for char in line {
            if escaped {
                if quote == "\"" && !"\"\\$`".contains(char) { current.append("\\") }
                current.append(char)
                escaped = false
            } else if quote == "'" {
                if char == "'" { quote = nil } else { current.append(char) }
            } else if char == "\\" {
                escaped = true
                started = true
            } else if quote == "\"" {
                if char == "\"" { quote = nil } else { current.append(char) }
            } else if char == "'" || char == "\"" {
                quote = char
                started = true
            } else if char.isWhitespace {
                if started { args.append(current) }
                current = ""
                started = false
            } else {
                current.append(char)
                started = true
            }
        }
        if escaped || quote != nil { return nil }
        if started { args.append(current) }
        return args
    }
}

extension EditableProject {
    /// What the sheet must not save, in words for the banner; nil when the draft can go to the daemon. The daemon
    /// checks paths and commands itself; these are the fields the `config` object cannot express faithfully.
    var problem: String? {
        let keys = services.map { $0.key.trimmingCharacters(in: .whitespaces) }
        if let duplicate = keys.first(where: { key in keys.filter { $0 == key }.count > 1 }) {
            return "two services are named \(duplicate)"
        }
        // A port that is not a number would be sent as 0 and pass the daemon's check (fix review, F-05).
        if let bad = services.first(where: { !$0.port.isEmpty && UInt16($0.port.trimmingCharacters(in: .whitespaces)) == nil }) {
            return "the port of \(bad.key) must be a number from 0 to 65535"
        }
        for service in services {
            if let step = service.deploy?.steps.first(where: { Argv.split($0.argv) == nil }) {
                return "deploy step \(step.index + 1) of \(service.key) has an unclosed quote or a trailing backslash"
            }
        }
        return nil
    }
}
