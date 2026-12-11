// The app's one store: the daemon link, the mirrored snapshot, and what the panel and Settings show.
// Views read it and call its methods; every async step lives here, never in a view.
import AppKit
import Foundation
import MacKit
import Observation
import RunDevCore

/// The open sheet: which form, the draft it edits, and the revision it loaded (for `stale`).
struct SheetState: Identifiable, Equatable {
    enum Kind: Equatable { case newProject, editProject(String), newService(String), deploy(String) }
    var kind: Kind
    var draft: EditableProject
    var revision: String
    var serviceKey = ""
    var id: String {
        switch kind {
        case .newProject: "sheet-new-project"
        case .editProject(let name): "sheet-project:\(name)"
        case .newService(let name): "sheet-new-service:\(name)"
        case .deploy(let name): "sheet-deploy:\(name)"
        }
    }
}

@MainActor
@Observable
final class AppStore {
    static let staleBanner = "changed in the terminal dashboard, reloaded"

    var projects: [ProjectItem] = []
    var logs: [LogItem] = []
    /// No snapshot yet: the daemon is starting or unreachable.
    var waiting = true
    var connectionProblem: String?
    var terminalConnected = false
    var tab: PanelTab = .services
    var search = "" {
        didSet { if search != oldValue { serviceFocus = nil } }
    }
    /// Set by a `rundev://service/<project>/<service>` link: the Services tab shows exactly that service (review C38).
    var serviceFocus: String?
    var filter = "all"
    var openSheet: SheetState?
    var banner: String?
    var settingsPane = "general"
    /// Settings > Proxy and certificates: the daemon's `setup_check` answer, loaded when the pane opens.
    var setupState: ActionResult?
    /// Per project: the Deploy pill title while a prepared token is alive.
    var deployTitles: [String: String] = [:]
    var deployTokens: [String: (token: String, expires: Date)] = [:]
    var lastPoll = Date()
    var proxyLine = "Waiting for the rundev daemon"
    var starred = UserDefaults.standard.bool(forKey: "starred")
    let inFlight = InFlightActions()
    let about = AboutModel()

    @ObservationIgnored private var connection: DaemonConnection?
    /// CPU and RAM are streamed only while the panel is open: the daemon scans only for subscribers (U6), and a
    /// closed panel must cost close to nothing (perf.sh app, panel closed).
    @ObservationIgnored private var panelOpen = false
    @ObservationIgnored private var lastSeq = 0
    @ObservationIgnored private var followedLogs: Set<String> = []
    @ObservationIgnored private var nextLogID = 0
    @ObservationIgnored let demo: Bool

    init(demo: Bool = false) {
        self.demo = demo
    }

    var services: [ServiceItem] { projects.flatMap(\.services) }
    var upCount: Int { services.filter(\.isUp).count }
    var crashed: [ServiceItem] { services.filter { $0.status == "crashed" } }
    var failedDeploys: [ProjectItem] { projects.filter { $0.deploy?.state == "failed" } }

    /// "5/6 up", or the first crashed service.
    var health: (text: String, signal: Signal) {
        if let first = crashed.first { return ("\(first.name) crashed", .crit) }
        if services.isEmpty { return ("no services", .unknown) }
        return ("\(upCount)/\(services.count) up", upCount == services.count ? .ok : .warn)
    }

    var needsAttention: Bool { !crashed.isEmpty || !failedDeploys.isEmpty }

    static func describe(_ proxy: Proxy?) -> String {
        guard let proxy else { return "Waiting for the rundev daemon" }
        if proxy.state == "failed" { return "Not serving: \(proxy.reason ?? "unknown reason")" }
        return "Serving HTTP on :\(proxy.http_port ?? 0) and HTTPS on :\(proxy.https_port ?? 0) (80 and 443 forward here)"
    }

    func matches(_ text: String) -> Bool {
        search.isEmpty || text.localizedCaseInsensitiveContains(search)
    }

    // MARK: Daemon link

    /// Connects (starting the daemon when allowed) and mirrors its state from then on. When the daemon goes away
    /// (an update, a crash), it reconnects with backoff and subscribes again (review C18).
    func start() async {
        if demo { return }
        var delay = Duration.seconds(1)
        while connection == nil {
            let link = DaemonConnection()
            do {
                try await connectStartingDaemon(link)
                connection = link
                connectionProblem = nil
                if panelOpen { await setResourceWatch(true) }
                await followLogs()
            } catch {
                connectionProblem = "\(error)"
                try? await Task.sleep(for: delay)
                delay = min(delay * 2, .seconds(30))
            }
        }
    }

    /// Only the link in use counts: a link that failed its handshake closes too, after a newer one may be up.
    private func connectionClosed(_ link: ObjectIdentifier) {
        guard let current = connection, ObjectIdentifier(current) == link else { return }
        connection = nil
        followedLogs = []
        lastSeq = 0 // a new daemon numbers its events from 1 again
        waiting = true
        connectionProblem = "the rundev daemon stopped; reconnecting"
        Task { await start() }
    }

    /// Streams the log of every service and deploy and loads its recent lines, so the Logs tab and the deploy
    /// log are live (review C17). Called after connecting and when projects change.
    func followLogs() async {
        guard let connection else { return }
        let sources = Set(projects.flatMap { project in
            ["deploy:\(project.name)"] + project.services.map { "service:\(project.name)/\($0.name)" }
        })
        let added = sources.subtracting(followedLogs)
        guard !added.isEmpty else { return }
        followedLogs.formUnion(added)
        // Log events go only to subscribers of `logs:<source>` (PROTOCOL "Logs").
        _ = try? await connection.request(["type": "subscribe", "topics": added.sorted().map { "logs:\($0)" }])
        for source in added.sorted() {
            if case .logs(let reply)? = try? await connection.request(["type": "get_logs", "source": source, "tail": 100]) {
                appendLogs(source: source, lines: reply.lines ?? [])
            }
        }
    }

    private func appendLogs(source: String, lines: [LogLine]) {
        for line in lines {
            nextLogID += 1
            logs.append(LogItem(id: nextLogID, source: source, tsMs: line.ts_ms ?? 0,
                                stream: line.stream ?? "stdout", text: line.text ?? ""))
        }
        if logs.count > 500 { logs.removeFirst(logs.count - 500) }
    }

    private func connectStartingDaemon(_ link: DaemonConnection) async throws {
        let handler: @Sendable (DaemonMessage) -> Void = { [weak self] message in
            Task { @MainActor in self?.apply(message) }
        }
        let linkID = ObjectIdentifier(link)
        let closed: @Sendable () -> Void = { [weak self] in
            Task { @MainActor in self?.connectionClosed(linkID) }
        }
        do {
            try link.connect(client: "app", version: AboutModel.version, onMessage: handler, onClose: closed)
            return
        } catch where ProcessInfo.processInfo.environment["RUNDEV_AUTOSTART"] != "0" && !"\(error)".hasSuffix("update Run.dev") {
            // Not for a daemon of another protocol: starting one more would not help, and its "update Run.dev"
            // message must reach the user as it is (review C19).
            try DaemonLauncher.start()
        }
        for _ in 0..<50 {
            try await Task.sleep(for: .milliseconds(100))
            if (try? link.connect(client: "app", version: AboutModel.version, onMessage: handler, onClose: closed)) != nil { return }
        }
        throw DaemonError("rundev daemon did not start")
    }

    func request(_ body: sending [String: Any]) async throws -> DaemonMessage {
        guard let connection else { throw DaemonError("not connected to the rundev daemon") }
        return try await connection.request(body)
    }

    func apply(_ message: DaemonMessage) {
        switch message {
        case .snapshot(let snapshot):
            lastSeq = snapshot.seq ?? lastSeq
            projects = (snapshot.projects ?? []).map(ProjectItem.init).sorted { $0.name < $1.name }
            terminalConnected = (snapshot.clients ?? []).contains { $0.name == "tui" }
            proxyLine = Self.describe(snapshot.proxy)
            waiting = false
            connectionProblem = nil
            lastPoll = Date()
            Task { await followLogs() }
        case .event(let event):
            guard event.seq > lastSeq else { return }
            lastSeq = event.seq
            lastPoll = Date()
            applyEvent(event.body)
        default:
            break
        }
    }

    private func applyEvent(_ body: EventBody) {
        switch body {
        case .service(let event):
            guard let project = event.project, let service = event.service,
                  let p = projects.firstIndex(where: { $0.name == project }) else { return }
            let item = ServiceItem(project: project, name: service.name ?? "", status: service.status ?? "stopped",
                                   port: service.port ?? 0, domain: service.domain ?? "", reason: service.reason)
            if item.status == "crashed", projects[p].services.first(where: { $0.name == item.name })?.status != "crashed", notifyCrash {
                Notifier.post("\(item.id) crashed", item.reason ?? "Open Run.dev to diagnose it.")
            }
            if let s = projects[p].services.firstIndex(where: { $0.name == item.name }) {
                let old = projects[p].services[s]
                projects[p].services[s] = ServiceItem(project: item.project, name: item.name, status: item.status, port: item.port,
                                                      domain: item.domain, reason: item.reason,
                                                      cpuPermille: old.cpuPermille, rssBytes: old.rssBytes)
            } else {
                projects[p].services.append(item)
            }
        case .project(let event):
            guard let project = event.project.map(ProjectItem.init) else { return }
            var merged = project
            if let old = projects.first(where: { $0.name == project.name }) {
                for (index, service) in merged.services.enumerated() {
                    if let previous = old.services.first(where: { $0.name == service.name }) {
                        merged.services[index].cpuPermille = previous.cpuPermille
                        merged.services[index].rssBytes = previous.rssBytes
                    }
                }
            }
            projects.removeAll { $0.name == project.name }
            projects.append(merged)
            projects.sort { $0.name < $1.name }
            Task { await followLogs() }
        case .projectRemoved(let event):
            projects.removeAll { $0.name == event.name }
        case .clients(let event):
            terminalConnected = (event.clients ?? []).contains { $0.name == "tui" }
        case .proxy(let event):
            proxyLine = Self.describe(event.proxy)
        case .deploy(let event):
            guard let name = event.project, let p = projects.firstIndex(where: { $0.name == name }), let deploy = event.deploy else { return }
            projects[p].deploy = DeployItem(state: deploy.state ?? "", startedMs: deploy.started_ms,
                                            durationMs: deploy.duration_ms, reason: deploy.reason, countToday: deploy.count_today)
            if deploy.state != "running" {
                deployTitles[name] = nil
                if notifyDeploy { Notifier.post("\(name) deploy \(deploy.state ?? "finished")", deploy.reason ?? "") }
            }
        case .log(let event):
            appendLogs(source: event.source ?? "", lines: event.lines ?? [])
        case .resources(let event):
            for figure in event.services ?? [] {
                for p in projects.indices {
                    if let s = projects[p].services.firstIndex(where: { $0.id == figure.id }) {
                        projects[p].services[s].cpuPermille = figure.cpu_permille ?? 0
                        projects[p].services[s].rssBytes = figure.rss_bytes ?? 0
                    }
                }
            }
        default:
            break
        }
    }
}

/// Starts `rundev daemon` detached, from the same tool search path the CLI uses.
enum DaemonLauncher {
    /// The rundev inside this bundle first: it is the version the app was built with (review C20). An older
    /// rundev elsewhere on the PATH (a 0.3 build in ~/.cargo/bin) has no `daemon` or `shell` command at all.
    static func binary() throws -> String {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let bundled = Bundle.main.resourceURL.map { $0.appendingPathComponent("rundev").path }
        let candidates = [bundled].compactMap { $0 } + ["\(home)/.local/bin/rundev", "/opt/homebrew/bin/rundev", "/usr/local/bin/rundev", "\(home)/.cargo/bin/rundev"]
            + (ProcessInfo.processInfo.environment["PATH"] ?? "").split(separator: ":").map { "\($0)/rundev" }
        guard let binary = candidates.first(where: { FileManager.default.isExecutableFile(atPath: $0) }) else {
            throw DaemonError("rundev is not installed: run the installer from getrun.dev")
        }
        return binary
    }

    static func start() throws {
        let binary = try binary()
        let process = Process()
        process.executableURL = URL(fileURLWithPath: binary)
        process.arguments = ["daemon"]
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        try process.run()
    }
}

extension AppStore {
    /// The panel appeared or closed: start or stop the resource stream.
    func panelVisible(_ visible: Bool) {
        guard visible != panelOpen else { return }
        panelOpen = visible
        Task { await setResourceWatch(visible) }
    }

    fileprivate func setResourceWatch(_ on: Bool) async {
        guard let connection else { return }
        _ = try? await connection.request(["type": on ? "subscribe" : "unsubscribe", "topics": ["resources"]])
    }
}
