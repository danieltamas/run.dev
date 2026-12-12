// `RunDev --render-screenshots <dir> [--all-looks] [--stress]` (docs/PROTOCOL.md "App renders"): every
// screen from DemoStore at 2x, offscreen (an NSHostingView in a window never shown), plus manifest.json
// with each probed control's frame and each probed text's truncation.
import AppKit
import MacKit
import SwiftUI

@MainActor
final class ProbeCollector {
    var records: [ProbeRecord] = []
}

@MainActor
enum RenderCommand {
    static let looks: [(name: String, look: Look)] = [("rundev", .agencil), ("solidGlass", .solidGlass), ("solidGlassLight", .solidGlassLight)]
    static let scale: CGFloat = 2
    static let slicesPerLook = 4
    /// Taller than any content-sized screen, so measuring never clips.
    private static let measureLimit: CGFloat = 4000

    /// One host and one never-shown window for every render: building a window per screen cost more than the
    /// drawing itself.
    private static let host = NSHostingView(rootView: AnyView(EmptyView()))
    private static let window: NSWindow = {
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = host
        return window
    }()

    /// Layout runs on one thread per process, so the screens split into parts (look x half) that render in child
    /// processes at once; their manifests merge into one.
    static func run(directory: URL, allLooks: Bool, stress: Bool) throws {
        let selected = allLooks ? looks.map(\.name) : [looks[0].name]
        var children: [(process: Process, manifest: String)] = []
        for name in selected {
            for slice in 0..<slicesPerLook {
                let child = Process()
                child.executableURL = URL(fileURLWithPath: CommandLine.arguments[0]).standardizedFileURL
                child.arguments = ["--render-screenshots", directory.path, "--look", name, "--slice", String(slice)]
                    + (stress ? ["--stress"] : [])
                try child.run()
                children.append((child, "manifest-\(name)-\(slice).json"))
            }
        }
        var renders: [[String: Any]] = []
        for child in children {
            child.process.waitUntilExit()
            guard child.process.terminationStatus == 0 else {
                throw CocoaError(.fileWriteUnknown, userInfo: [NSFilePathErrorKey: child.manifest])
            }
            let url = directory.appendingPathComponent(child.manifest)
            let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
            renders += object?["renders"] as? [[String: Any]] ?? []
            try FileManager.default.removeItem(at: url)
        }
        let manifest = try JSONSerialization.data(withJSONObject: ["scale": Int(scale), "renders": renders], options: [.sortedKeys])
        try manifest.write(to: directory.appendingPathComponent("manifest.json"), options: .atomic)
    }

    /// `--look <name> --slice <n>`: one part, drawn by a child process: every `slicesPerLook`-th screen from `n`.
    static func runPart(directory: URL, look name: String, slice: Int, stress: Bool) throws {
        Format.locale = Locale(identifier: "en_US_POSIX")
        guard let entry = looks.first(where: { $0.name == name }) else { throw CocoaError(.fileReadUnknown) }
        let all = screens(stress: stress)
        let part = all.enumerated().filter { $0.offset % slicesPerLook == slice }.map(\.element)
        try run(directory: directory, looks: [entry], screens: part, manifest: "manifest-\(name)-\(slice).json")
    }

    private static func run(directory: URL, looks selected: [(name: String, look: Look)], screens: [Screen], manifest name: String) throws {
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.prohibited)
        var renders: [[String: Any]] = []
        // PNG encoding is the slowest step and needs no main thread: a few run beside the next layouts.
        let encoders = DispatchQueue(label: "rundev.render.png", attributes: .concurrent)
        let slots = DispatchSemaphore(value: 4)
        let group = DispatchGroup()
        let failure = RenderFailure()
        for (name, look) in selected {
            Appearance.shared.look = look
            try FileManager.default.createDirectory(at: directory.appendingPathComponent(name), withIntermediateDirectories: true)
            for screen in screens {
                let shot = try render(screen.view(), width: screen.width, height: screen.height)
                let file = "\(name)/\(screen.name).png"
                let bitmap = UncheckedBitmap(rep: shot.bitmap)
                let target = directory.appendingPathComponent(file)
                slots.wait()
                encoders.async(group: group) {
                    defer { slots.signal() }
                    guard let png = bitmap.rep.representation(using: .png, properties: [:]) else { failure.set(file); return }
                    do { try png.write(to: target, options: .atomic) } catch { failure.set(file) }
                }
                let overflow = shot.probes.contains { $0.frame.maxX > shot.size.width + 0.5 || $0.frame.minX < -0.5 }
                var entry: [String: Any] = [
                    "look": name, "screen": screen.name, "file": file,
                    "width_pt": Double(shot.size.width), "height_pt": Double(shot.size.height), "overflow_x": overflow,
                    "controls": shot.probes.filter { if case .control = $0.kind { true } else { false } }.map { $0.manifest() },
                    "texts": shot.probes.filter { if case .text = $0.kind { true } else { false } }.map { $0.manifest() },
                ]
                if let sheet = screen.sheet { entry["sheet"] = sheet }
                renders.append(entry)
            }
        }
        group.wait()
        if let file = failure.file { throw CocoaError(.fileWriteUnknown, userInfo: [NSFilePathErrorKey: file]) }
        let manifest = try JSONSerialization.data(withJSONObject: ["scale": Int(scale), "renders": renders], options: [.sortedKeys])
        try manifest.write(to: directory.appendingPathComponent(name), options: .atomic)
    }

    struct Screen {
        let name: String
        let width: CGFloat
        let height: CGFloat?
        var sheet: String? = nil
        let view: @MainActor () -> AnyView
    }

    static func screens(stress: Bool) -> [Screen] {
        var all: [Screen] = []
        for tab in PanelTab.allCases {
            for (suffix, state) in [("", stress ? DemoState.stress : .normal), ("-empty", .empty), ("-waiting", .waiting)] {
                all.append(Screen(name: "panel-\(tab.rawValue)\(suffix)", width: Size.panelWidth, height: nil) {
                    let store = DemoStore.make(state)
                    store.tab = tab
                    return AnyView(PanelView(store: store))
                })
            }
        }
        // States a press opens: a row's menu, a deploy running, a refused deploy, the Logs tab on one domain.
        let states: [(String, PanelTab, (AppStore) -> Void)] = [
            ("panel-services-menu", .services, { store in
                guard let service = store.service("harbor/api") else { return }
                store.openMenu = OpenMenu(id: service.row, entries: [
                    MenuEntry(title: "Stop", symbol: "stop.fill", tint: Theme.crit),
                    MenuEntry(title: "Restart", symbol: "arrow.clockwise", tint: Theme.warn), .divider("run"),
                    MenuEntry(title: "Open \(service.domain)", symbol: "safari", tint: Theme.accent),
                    MenuEntry(title: "Show logs", symbol: "text.alignleft"),
                    MenuEntry(title: "Open shell", symbol: "terminal", tint: Theme.ok),
                    MenuEntry(title: "Diagnose", symbol: "stethoscope", tint: Theme.warn), .divider("deploy"),
                    MenuEntry(title: "Deploy", symbol: "arrow.up.circle.fill", tint: Theme.accent),
                    MenuEntry(title: "Edit deploy steps", symbol: "slider.horizontal.3"),
                ])
            }),
            ("panel-services-deploying", .services, { store in
                store.projects[0].services[0].deploy = DeployItem(state: "running", startedMs: Int(DemoStore.now.timeIntervalSince1970 * 1000) - 42_000)
                store.logs.append(LogItem(id: 9, source: "deploy:harbor/api", tsMs: 0, stream: "stdout", text: "step 2/3: ./deploy.sh production"))
            }),
            ("panel-services-refused", .services, { store in
                store.rowNotes["lumen/api"] = "4 files have uncommitted changes"
            }),
            ("panel-logs-filtered", .logs, { store in store.logFocus = "service:harbor/api" }),
        ]
        for (name, tab, apply) in states {
            all.append(Screen(name: name, width: Size.panelWidth, height: nil) {
                let store = DemoStore.make(.normal)
                store.tab = tab
                apply(store)
                return AnyView(PanelView(store: store))
            })
        }
        all.append(Screen(name: "shell-window", width: ShellView.windowSize.width, height: ShellView.windowSize.height) {
            let store = DemoStore.make(.normal)
            let model = ShellModel(serviceID: "harbor/api", path: "/Users/you/code/harbor/api")
            model.git = GitState(branch: "main", head: "4f2c9a1", subject: "fix: retry the health probe once", when: "2 hours ago",
                                 changes: [" M src/server.ts", "?? src/routes/health.ts"], ahead: 1, behind: 0, upstream: true)
            model.message = "feat: health route"
            model.cloakVault = true
            model.env = EnvListing(cloak: true, cloakError: nil, vars: [
                EnvVar(name: "DATABASE_URL", source: "cloak", value: "postgres://demo@127.0.0.1/harbor"),
                EnvVar(name: "NODE_ENV", source: "dotenv", value: "development"),
                EnvVar(name: "PORT", source: "yaml", value: "4000"),
            ])
            model.revealed = ["PORT"]
            return AnyView(ShellView(store: store, model: model))
        })
        let settings = Size.settingsMin
        for pane in SettingsPane.allCases {
            all.append(Screen(name: "settings-\(pane.rawValue)", width: settings.width, height: settings.height) {
                let store = DemoStore.make(.normal)
                store.settingsPane = pane.rawValue
                return AnyView(SettingsView(store: store))
            })
        }
        let sheets: [(String, (AppStore) -> Void)] = [
            ("sheet-new-project", { $0.openNewProject() }),
            ("sheet-new-service", { $0.openNewService("harbor") }),
            ("sheet-deploy", { $0.openDeploy("harbor", "api") }),
            ("sheet-new-project-stale", { $0.openNewProject(); $0.banner = AppStore.staleBanner }),
        ]
        for (name, open) in sheets {
            let store = DemoStore.make(.normal)
            open(store)
            let sheet = store.openSheet
            all.append(Screen(name: name, width: settings.width, height: settings.height, sheet: sheet?.id) {
                AnyView(SheetShot(store: store, sheet: sheet))
            })
        }
        all.append(Screen(name: "about", width: Size.panelWidth, height: nil) {
            AnyView(AboutView(store: DemoStore.make(.normal)).padding(Space.panelInset).frame(width: Size.panelWidth).background(Backdrop()))
        })
        return all
    }

    static func render(_ view: AnyView, width: CGFloat, height: CGFloat?) throws -> (bitmap: NSBitmapImageRep, size: CGSize, probes: [ProbeRecord]) {
        let collector = ProbeCollector()
        let root = view
            .frame(width: width, height: height, alignment: .top)
            .coordinateSpace(name: ProbeSpace.name)
            .onPreferenceChange(ProbeKey.self) { value in MainActor.assumeIsolated { collector.records = value } }
            .houseScheme()
            .environment(\.stillImage, true)
            .environment(\.demoNow, DemoStore.now)
            // A fresh identity per screen: the shared host would otherwise diff against the previous screen and keep
            // its view state, such as the selected tab (review C36).
            .id(UUID())
        host.rootView = AnyView(root)
        // A content-sized screen is measured unconstrained: the shared host still has the previous screen's frame.
        if height == nil {
            window.setContentSize(CGSize(width: width, height: measureLimit))
            host.frame = CGRect(x: 0, y: 0, width: width, height: measureLimit)
            host.layoutSubtreeIfNeeded()
        }
        let size = CGSize(width: width, height: height ?? host.fittingSize.height.rounded(.up))
        window.setContentSize(size)
        host.frame = CGRect(origin: .zero, size: size)
        host.layoutSubtreeIfNeeded()
        // One turn of the run loop delivers the probes' preference change.
        RunLoop.main.run(until: Date().addingTimeInterval(0.002))
        guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width * scale), pixelsHigh: Int(size.height * scale),
                                            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else {
            throw CocoaError(.fileWriteUnknown)
        }
        bitmap.size = size
        host.cacheDisplay(in: host.bounds, to: bitmap)
        return (bitmap, size, collector.records)
    }
}

/// A drawn bitmap handed to an encoder thread; nothing touches it on the main thread after that.
private struct UncheckedBitmap: @unchecked Sendable {
    let rep: NSBitmapImageRep
}

/// The first PNG that could not be written, from any encoder thread.
private final class RenderFailure: @unchecked Sendable {
    private let lock = NSLock()
    private var first: String?
    func set(_ file: String) { lock.withLock { if first == nil { first = file } } }
    var file: String? { lock.withLock { first } }
}

/// A sheet as it looks open over Settings, for the renders.
struct SheetShot: View {
    let store: AppStore
    let sheet: SheetState?

    var body: some View {
        ZStack {
            Backdrop()
            if let sheet {
                ModalFrame(title: store.sheetTitle(sheet), detail: store.sheetDetail(sheet), footer: store.sheetFooter) {
                    SheetBody(store: store)
                }
            }
        }
    }
}
