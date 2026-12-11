// The app's one store: the daemon link, the mirrored snapshot, and what the panel and Settings show.
// Views read it and call its methods; every async step lives here, never in a view.
import AppKit
import Foundation
import MacKit
import Observation
import RunDevCore

/// The open sheet: which form, the draft it edits, and the revision it loaded (for `stale`).
struct SheetState: Identifiable, Equatable {
    enum Kind: Equatable { case newProject, editProject(String), newService(String), editService(String), deploy(String) }
    var kind: Kind
    var draft: EditableProject
    var revision: String
    var serviceKey = ""
    var id: String {
        switch kind {
        case .newProject: "sheet-new-project"
        case .editProject(let name): "sheet-project:\(name)"
        case .newService(let name): "sheet-new-service:\(name)"
        case .editService(let name): "sheet-service:\(name)/\(serviceKey)"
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
    var starring = false
    /// The open diagnosis card: which service, and its answer once it comes.
    var diagnosis: Diagnosis?
    /// Set by a service's Show logs: the Logs tab shows only that source until cleared.
    var logFocus: String?
    /// Settings kept outside the store (UserDefaults, config.yaml, login items) read this, so a write redraws them.
    var settingsRevision = 0
    let inFlight = InFlightActions()
    let about = AboutModel()
    /// Settings > More apps, read from the owner's registry as Agencil reads it; inert in the demo state.
    @ObservationIgnored let apps: MoreAppsStore

    @ObservationIgnored private var connection: DaemonConnection?
    @ObservationIgnored private var starting = false
    @ObservationIgnored private let inbox = MessageInbox()
    /// CPU and RAM are streamed only while the panel is open: the daemon scans only for subscribers (U6), and a
    /// closed panel must cost close to nothing (perf.sh app, panel closed).
    @ObservationIgnored private var panelOpen = false
    @ObservationIgnored private var lastSeq = 0
    @ObservationIgnored private var followedLogs: Set<String> = []
    @ObservationIgnored private var nextLogID = 0
    @ObservationIgnored let demo: Bool

    init(demo: Bool = false) {
        self.demo = demo
        apps = demo ? MoreAppsStore.demo(now: DemoStore.now) : MoreAppsStore(directory: rundevHome())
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
        // One reconnect loop at a time: a close during the first connect must not start a second one (perf audit #3).
        if demo || starting { return }
        starting = true
        defer { starting = false }
        var delay = Duration.seconds(1)
        while connection == nil {
            do {
                let link = try await connectStartingDaemon()
                connection = link
                connectionProblem = nil
                if panelOpen {
                    await setResourceWatch(true)
                    await followLogs()
                }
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
    /// log are live (review C17). Only while the panel is open: a closed panel takes no log traffic (perf audit #1).
    func followLogs() async {
        guard let connection, panelOpen else { return }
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

    /// A new link per attempt (a link connects once), off the main actor: the handshake waits up to 3 s.
    private func connectStartingDaemon() async throws -> DaemonConnection {
        let inbox = self.inbox
        let attempt: @Sendable () async throws -> DaemonConnection = { [weak self] in
            let link = DaemonConnection()
            let linkID = ObjectIdentifier(link)
            let closed: @Sendable () -> Void = { Task { @MainActor in self?.connectionClosed(linkID) } }
            let handler: @Sendable (DaemonMessage) -> Void = { message in
                if inbox.push(message) { Task { @MainActor in self?.drainInbox() } }
            }
            try await Task.detached {
                try link.connect(client: "app", version: AboutModel.version, onMessage: handler, onClose: closed)
            }.value
            return link
        }
        do {
            return try await attempt()
        } catch where ProcessInfo.processInfo.environment["RUNDEV_AUTOSTART"] != "0" && !"\(error)".hasSuffix("update Run.dev") {
            // Not for a daemon of another protocol: starting one more would not help, and its "update Run.dev"
            // message must reach the user as it is (review C19).
            try DaemonLauncher.start()
        }
        for _ in 0..<50 {
            try await Task.sleep(for: .milliseconds(100))
            if let link = try? await attempt() { return link }
        }
        throw DaemonError("rundev daemon did not start")
    }

    /// Applies every queued message in one main-actor turn. After an overflow the queue was dropped, so the
    /// state comes back whole from a fresh snapshot instead of from a gap.
    private func drainInbox() {
        let (messages, overflowed) = inbox.take()
        for message in messages { apply(message) }
        if overflowed {
            Task { if let snapshot = try? await request(["type": "get_snapshot"]) { apply(snapshot) } }
        }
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
            // One index per event, and a write only for a figure that changed: an unchanged write still
            // invalidates every view that reads `projects` (perf audit #8).
            var where_: [String: (Int, Int)] = [:]
            for p in projects.indices {
                for s in projects[p].services.indices { where_[projects[p].services[s].id] = (p, s) }
            }
            for figure in event.services ?? [] {
                guard let id = figure.id, let (p, s) = where_[id] else { continue }
                let cpu = figure.cpu_permille ?? 0, rss = figure.rss_bytes ?? 0
                if projects[p].services[s].cpuPermille != cpu { projects[p].services[s].cpuPermille = cpu }
                if projects[p].services[s].rssBytes != rss { projects[p].services[s].rssBytes = rss }
            }
        default:
            break
        }
    }
}

/// Daemon messages on their way to the main actor: one drain task per burst instead of one task per message, and
/// a bound, so a service that floods its log cannot queue memory faster than the panel applies it (perf audit #1).
final class MessageInbox: @unchecked Sendable {
    static let limit = 2000
    private let lock = NSLock()
    private var queue: [DaemonMessage] = []
    private var scheduled = false
    private var overflowed = false

    /// Queues a message; true when the caller must schedule a drain.
    func push(_ message: DaemonMessage) -> Bool {
        lock.withLock {
            if queue.count >= Self.limit {
                queue.removeAll(keepingCapacity: true)
                overflowed = true
            }
            queue.append(message)
            defer { scheduled = true }
            return !scheduled
        }
    }

    func take() -> (messages: [DaemonMessage], overflowed: Bool) {
        lock.withLock {
            defer { queue = []; scheduled = false; overflowed = false }
            return (queue, overflowed)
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
    /// The panel appeared or closed: start or stop the resource and log streams. On open the recent log tail is
    /// loaded again, so the Logs tab is current without streaming while nobody looks.
    func panelVisible(_ visible: Bool) {
        guard visible != panelOpen else { return }
        panelOpen = visible
        Task {
            await setResourceWatch(visible)
            if visible {
                logs = []
                await followLogs()
            } else if let connection, !followedLogs.isEmpty {
                let topics = followedLogs.sorted().map { "logs:\($0)" }
                followedLogs = []
                _ = try? await connection.request(["type": "unsubscribe", "topics": topics])
            }
        }
    }

    fileprivate func setResourceWatch(_ on: Bool) async {
        guard let connection else { return }
        _ = try? await connection.request(["type": on ? "subscribe" : "unsubscribe", "topics": ["resources"]])
    }
}
