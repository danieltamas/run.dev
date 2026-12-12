import AppKit
import MacKit
import SwiftUI

/// One shell window per URL, opened like RMJ's run report: its own titled window, never another app.
@MainActor
enum ShellWindows {
    private static var open: [String: NSWindow] = [:]

    static func show(store: AppStore, service: ServiceItem) {
        if let window = open[service.id] {
            window.makeKeyAndOrderFront(nil)
            AppLifecycle.activate()
            return
        }
        let path = store.projects.first { $0.name == service.project }?.config.services.first { $0.key == service.name }?.path ?? ""
        let model = ShellModel(serviceID: service.id, path: path)
        let host = NSHostingView(rootView: ShellView(store: store, model: model).houseScheme())
        // The window's size is the owner's: the content must not pin it to its own ideal size.
        host.sizingOptions = []
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: ShellView.windowSize),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.contentView = host
        window.title = "Run.dev shell - \(service.domain.isEmpty ? service.name : service.domain)"
        window.titlebarAppearsTransparent = true
        window.minSize = ShellView.minimumSize
        window.isReleasedWhenClosed = false
        window.center()
        open[service.id] = window
        store.shellWindow(open: true)
        var token: NSObjectProtocol?
        token = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { _ in
            MainActor.assumeIsolated {
                model.stop()
                open[service.id] = nil
                store.shellWindow(open: false)
                token.map(NotificationCenter.default.removeObserver)
            }
        }
        model.start()
        window.makeKeyAndOrderFront(nil)
        AppLifecycle.activate()
    }
}

/// The shell window: the URL's telemetry, its repo and its actions on the left; its shell, with the service's env,
/// on the right.
struct ShellView: View {
    let store: AppStore
    @Bindable var model: ShellModel

    static let windowSize = CGSize(width: 1120, height: 720)
    static let minimumSize = CGSize(width: 820, height: 480)
    static let sidebarWidth: CGFloat = 320
    /// The transparent title bar's height: a solid strip there keeps scrolled content out from under the window controls.
    static let titleBarHeight: CGFloat = 28

    var body: some View {
        let service = store.service(model.serviceID)
        VStack(spacing: 0) {
            Theme.canvas
                .frame(height: Self.titleBarHeight)
                .overlay(alignment: .bottom) { Rectangle().fill(Theme.hairline).frame(height: 0.5) }
            HStack(spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.l) {
                        if let service {
                            ShellHero(service: service, cloak: model.cloakVault)
                            ShellTiles(store: store, service: service)
                            ShellGitCard(model: model)
                            ShellEnvCard(model: model)
                            ShellActions(store: store, model: model, service: service)
                            ShellErrors(store: store, service: service)
                        } else {
                            Text("This URL is no longer in your projects.").font(.house.meta).foregroundStyle(Theme.textTertiary)
                        }
                    }
                    .padding(Space.xl)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .scrollIndicators(.never)
                .frame(width: Self.sidebarWidth)
                .background(Theme.canvas.opacity(0.55))
                Rectangle().fill(Theme.hairline).frame(width: 0.5)
                ShellPane(store: store, model: model, service: service)
            }
        }
        .ignoresSafeArea(.container, edges: .top)
        .frame(minWidth: Self.minimumSize.width, maxWidth: .infinity, minHeight: Self.minimumSize.height, maxHeight: .infinity)
        .background(Backdrop())
    }
}

/// The env the URL runs with: each name, its source, and its value masked until revealed. Loaded on press,
/// because a Cloak vault asks for Touch ID.
private struct ShellEnvCard: View {
    @Bindable var model: ShellModel

    var body: some View {
        ShellCard(title: "Environment", symbol: "list.bullet.rectangle") {
            if let env = model.env {
                HStack(spacing: Space.s) {
                    Text("\(env.vars.count) variable\(env.vars.count == 1 ? "" : "s")").font(.house.metaStrong).foregroundStyle(Theme.textSecondary)
                    Spacer(minLength: 0)
                    Button("Reload") { model.loadEnv() }.buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.accent)
                    Button("Hide") { model.hideEnv() }.buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
                }
                if let error = env.cloakError {
                    Text("Cloak values not loaded: \(error)").font(.house.meta).foregroundStyle(Theme.crit).lineLimit(3).textSelection(.enabled)
                }
                ForEach(env.vars) { variable in
                    ShellEnvRow(variable: variable, shown: model.revealed.contains(variable.name)) { model.toggleReveal(variable.name) }
                }
            } else {
                Text(model.cloakVault ? "Includes the Cloak vault: loading asks for Touch ID." : "From .env files and the project YAML.")
                    .font(.house.meta).foregroundStyle(Theme.textTertiary)
                ShellButton(title: model.envLoading ? "Loading..." : "Show variables", symbol: "eye", tint: Theme.accent,
                            disabled: model.envLoading) { model.loadEnv() }
                if let error = model.envError {
                    Text(error).font(.house.meta).foregroundStyle(Theme.crit).lineLimit(4).textSelection(.enabled)
                }
            }
        }
    }
}

private struct ShellEnvRow: View {
    let variable: EnvVar
    let shown: Bool
    let toggle: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            HStack(spacing: Space.xs) {
                Text(variable.name).font(.house.mono).foregroundStyle(Theme.textPrimary).lineLimit(1).truncationMode(.middle)
                    .textSelection(.enabled)
                Spacer(minLength: Space.xs)
                SourceChip(source: variable.source)
                Button(action: toggle) {
                    Image(systemName: shown ? "eye.slash" : "eye").foregroundStyle(Theme.textTertiary)
                }
                .buttonStyle(.plain)
                .help(shown ? "Hide the value" : "Show the value")
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(variable.value ?? "", forType: .string)
                } label: {
                    Image(systemName: "doc.on.doc").foregroundStyle(Theme.textTertiary)
                }
                .buttonStyle(.plain)
                .help("Copy the value")
            }
            Text(shown ? (variable.value ?? "") : String(repeating: "•", count: 10))
                .font(.house.mono).foregroundStyle(shown ? Theme.textSecondary : Theme.textTertiary)
                .lineLimit(shown ? 4 : 1).truncationMode(.middle).textSelection(.enabled)
        }
        .padding(.vertical, Space.xxs)
    }
}

/// `.env`, `YAML` or `Cloak`, coloured so the vault's secrets stand out.
private struct SourceChip: View {
    let source: String

    var body: some View {
        let (label, tint): (String, Color) = switch source {
        case "cloak": ("Cloak", Theme.accent)
        case "yaml": ("YAML", Theme.warn)
        default: (".env", Theme.textSecondary)
        }
        Text(label).font(.house.badge).foregroundStyle(tint)
            .padding(.horizontal, Space.xs)
            .padding(.vertical, 1)
            .background(tint.opacity(0.14), in: Capsule())
    }
}

/// Shown when the URL's folder sits in a Cloak vault: its env carries the vault's secrets.
struct CloakBadge: View {
    var body: some View {
        Label("Cloak", systemImage: "lock.shield.fill")
            .font(.house.badge).foregroundStyle(Theme.accent)
            .padding(.horizontal, Space.s)
            .padding(.vertical, 2)
            .background(Theme.accent.opacity(0.14), in: Capsule())
            .overlay(Capsule().strokeBorder(Theme.accent.opacity(0.35), lineWidth: 0.5))
            .help("This folder is in a Cloak vault: the shell and the service get its secrets.")
    }
}

private struct ShellHero: View {
    let service: ServiceItem
    let cloak: Bool

    var body: some View {
        HStack(spacing: Space.l) {
            GlyphDisc(symbol: "bolt.horizontal.fill", color: Theme.accent, size: Size.iconButton + Space.xl)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Eyebrow(text: "Run.dev shell - \(service.project)")
                Text(service.domain.isEmpty ? service.name : service.domain).font(.house.header).foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                HStack(spacing: Space.xs) {
                    PulseDot(color: Format.color(service.status), live: service.isUp)
                    Text(service.status).font(.house.badge).foregroundStyle(Format.color(service.status))
                    if cloak { CloakBadge() }
                }
            }
            Spacer(minLength: 0)
        }
    }
}

/// CPU, memory, port and the last deploy, as tiles.
private struct ShellTiles: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        let metric = store.metrics[service.id] ?? Metric(cpuPermille: service.cpuPermille, rssBytes: service.rssBytes)
        let columns = [GridItem(.flexible(), spacing: Space.s), GridItem(.flexible(), spacing: Space.s)]
        LazyVGrid(columns: columns, spacing: Space.s) {
            tile("CPU", service.isUp ? Format.cpu(metric.cpuPermille) : "-", symbol: "cpu", tint: Theme.accent)
            tile("Memory", service.isUp ? Format.ram(metric.rssBytes) : "-", symbol: "memorychip", tint: Theme.ok)
            tile("Port", service.port > 0 ? ":\(service.port)" : "-", symbol: "point.3.connected.trianglepath.dotted", tint: Theme.warn)
            tile("Last deploy", service.deploy?.state ?? "never", symbol: "arrow.up.circle",
                 tint: service.deploy.map { Format.color($0.state) } ?? Theme.textTertiary)
        }
    }

    private func tile(_ label: String, _ value: String, symbol: String, tint: Color) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Label(label, systemImage: symbol).font(.house.eyebrow).foregroundStyle(tint)
            Text(value).font(.house.statSmall).monospacedDigit().foregroundStyle(Theme.textPrimary).lineLimit(1).minimumScaleFactor(0.7)
        }
        .padding(Space.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.wash.opacity(0.05), in: RoundedRectangle(cornerRadius: Radius.smallCard, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.smallCard, style: .continuous).strokeBorder(Theme.hairline, lineWidth: 0.5))
    }
}

/// Branch, HEAD, what is uncommitted and how far the branch is from origin.
private struct ShellGitCard: View {
    let model: ShellModel

    var body: some View {
        let git = model.git
        ShellCard(title: "Repository", symbol: "arrow.triangle.branch") {
            if let problem = git.problem {
                Text(problem).font(.house.meta).foregroundStyle(Theme.textTertiary).lineLimit(3)
            } else {
                fact("Branch", git.branch.isEmpty ? "detached HEAD" : git.branch, tint: git.onMain ? Theme.ok : Theme.warn)
                fact("HEAD", git.head.isEmpty ? "-" : "\(git.head) \(git.when)", tint: Theme.textSecondary)
                if !git.subject.isEmpty {
                    Text(git.subject).font(.house.meta).foregroundStyle(Theme.textSecondary).lineLimit(2)
                }
                fact("Uncommitted", "\(git.changes.count) file\(git.changes.count == 1 ? "" : "s")",
                     tint: git.changes.isEmpty ? Theme.textSecondary : Theme.warn)
                fact("Origin", git.upstream ? "\(git.ahead) ahead, \(git.behind) behind" : "no upstream",
                     tint: git.ahead > 0 || git.behind > 0 ? Theme.warn : Theme.textSecondary)
            }
        }
    }

    private func fact(_ label: String, _ value: String, tint: Color) -> some View {
        HStack(spacing: Space.s) {
            Text(label).font(.house.meta).foregroundStyle(Theme.textTertiary).frame(width: Size.detailLabel, alignment: .leading)
            Text(value).font(.house.badge).foregroundStyle(tint).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
        }
    }
}

/// Commit all to main, Push, Deploy, and the service's own controls.
private struct ShellActions: View {
    let store: AppStore
    @Bindable var model: ShellModel
    let service: ServiceItem

    var body: some View {
        ShellCard(title: "Actions", symbol: "bolt.fill") {
            TextField("Commit message", text: $model.message, axis: .vertical)
                .textFieldStyle(.plain).font(.house.body).lineLimit(1...3)
                .padding(Space.m)
                .background(Theme.wash.opacity(0.06), in: RoundedRectangle(cornerRadius: Radius.row, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Radius.row, style: .continuous).strokeBorder(Theme.hairline, lineWidth: 0.5))
            if model.commitArmed {
                Text("Commits these \(model.git.changes.count) files:").font(.house.metaStrong).foregroundStyle(Theme.warn)
                ForEach(model.git.changes.prefix(12), id: \.self) { line in
                    Text(line).font(.house.mono).foregroundStyle(Theme.textSecondary).lineLimit(1).truncationMode(.middle)
                }
                if model.git.changes.count > 12 {
                    Text("and \(model.git.changes.count - 12) more").font(.house.meta).foregroundStyle(Theme.textTertiary)
                }
            }
            HStack(spacing: Space.s) {
                ShellButton(title: model.commitArmed ? "Confirm commit" : "Commit all to main", symbol: "checkmark.circle.fill",
                            tint: Theme.ok, disabled: model.commitBlocker != nil || model.working) { model.commitPress() }
                if model.commitArmed {
                    Button("Cancel") { model.cancelCommit() }.buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
                }
            }
            if let blocker = model.commitBlocker, !model.git.changes.isEmpty || model.git.problem != nil {
                Text(blocker).font(.house.meta).foregroundStyle(Theme.textTertiary)
            }
            if model.git.ahead > 0 {
                ShellButton(title: "Push \(model.git.ahead) commit\(model.git.ahead == 1 ? "" : "s")", symbol: "arrow.up.to.line",
                            tint: Theme.accent, disabled: model.working) { model.push() }
            }
            if service.deployable {
                ShellButton(title: store.deployTitle(service), symbol: "arrow.up.circle.fill", tint: Theme.accent,
                            disabled: service.deploy?.state == "running") { store.launch(store.pressDeploy(service.id)) }
                if store.deployTitle(service) != "Deploy", service.deploy?.state != "running" {
                    Button("Cancel deploy") { store.cancelDeploy(service.id) }
                        .buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
                }
            }
            if let note = store.rowNotes[service.id] {
                Text(note).font(.house.meta).foregroundStyle(Theme.crit).lineLimit(4).textSelection(.enabled)
            }
            if let note = model.note {
                Text(note.text).font(.house.meta).foregroundStyle(note.ok ? Theme.ok : Theme.crit).lineLimit(4).textSelection(.enabled)
            }
            Rectangle().fill(Theme.hairline).frame(height: 0.5)
            HStack(spacing: Space.s) {
                ShellButton(title: service.isUp ? "Restart" : "Start", symbol: service.isUp ? "arrow.clockwise" : "play.fill",
                            tint: Theme.warn, disabled: false) {
                    store.launch(store.press(service.isUp ? "restart" : "start", service))
                }
                if service.isUp, !service.domain.isEmpty {
                    ShellButton(title: "Open", symbol: "safari", tint: Theme.accent, disabled: false) { store.openDomain(service.domain) }
                }
            }
            HStack(spacing: Space.s) {
                ShellButton(title: "Folder", symbol: "folder", tint: Theme.textSecondary, disabled: model.path.isEmpty) {
                    NSWorkspace.shared.open(URL(fileURLWithPath: model.path))
                }
                ShellButton(title: "Terminal", symbol: "apple.terminal", tint: Theme.textSecondary, disabled: false) {
                    store.openShellInTerminal(service)
                }
            }
        }
    }
}

/// The service's latest error lines, from the same log stream as the panel.
private struct ShellErrors: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        let errors = store.logs.filter { $0.source == "service:\(service.id)" && $0.stream == "stderr" }.suffix(4)
        if !errors.isEmpty {
            ShellCard(title: "Recent errors", symbol: "exclamationmark.triangle") {
                ForEach(Array(errors)) { line in
                    Text(line.text).font(.house.mono).foregroundStyle(Theme.crit).lineLimit(3).textSelection(.enabled)
                }
            }
        }
    }
}

/// The right side: a strip naming the shell, then the terminal running `rundev shell <url>`.
private struct ShellPane: View {
    let store: AppStore
    let model: ShellModel
    let service: ServiceItem?

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.s) {
                Image(systemName: "terminal").foregroundStyle(Theme.ok)
                Text(model.path.isEmpty ? "shell" : model.path).font(.house.mono).foregroundStyle(Theme.textSecondary)
                    .lineLimit(1).truncationMode(.head)
                Spacer(minLength: Space.s)
                if model.shellExited {
                    Text("shell exited").font(.house.badge).foregroundStyle(Theme.warn)
                }
                ShellButton(title: "New shell", symbol: "arrow.clockwise", tint: Theme.textSecondary, disabled: false) { model.restartShell() }
            }
            .padding(.horizontal, Space.l)
            .padding(.top, Space.m)
            .padding(.bottom, Space.m)
            Rectangle().fill(Theme.hairline).frame(height: 0.5)
            if let service {
                ShellTerminal(model: model, target: service.id)
                    .id(model.shellRun)
                    .padding(Space.m)
            }
        }
        .background(Theme.canvas)
    }
}

struct ShellCard<Content: View>: View {
    let title: String
    let symbol: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            Label(title, systemImage: symbol).font(.house.eyebrow).foregroundStyle(Theme.textTertiary).textCase(.uppercase)
            content
        }
        .padding(Space.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.wash.opacity(0.04), in: RoundedRectangle(cornerRadius: Radius.smallCard, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.smallCard, style: .continuous).strokeBorder(Theme.hairline, lineWidth: 0.5))
    }
}

struct ShellButton: View {
    let title: String
    let symbol: String
    let tint: Color
    let disabled: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Label(title, systemImage: symbol)
                .font(.house.control)
                .foregroundStyle(tint == Theme.textSecondary ? Theme.textPrimary : tint)
                .padding(.horizontal, Space.l)
                .frame(height: Size.control)
                .background(tint.opacity(hovering ? 0.22 : 0.14), in: Capsule())
                .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 0.5))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .opacity(disabled ? 0.45 : 1)
        .onHover { hovering = $0 }
    }
}
