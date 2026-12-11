// Every field of the project, service and deploy sheets, once: its control id (what a replay sets), the YAML
// key it binds (the render manifest's `binding`) and how it reads and writes the draft.
import Foundation
import MacKit
import SwiftUI

struct SheetField: Identifiable {
    let id: String
    let binding: String
    let title: String
    var detail: String? = nil
    var multiline = false
    let get: (EditableProject) -> String
    let set: (inout EditableProject, String) -> Void
}

enum SheetFields {
    static var project: [SheetField] { [
        SheetField(id: "project-name", binding: "name", title: "Name", detail: "Groups its services; the file name in the projects folder",
                   get: { $0.name }, set: { $0.name = $1 }),
    ] }

    static func service(_ key: String) -> [SheetField] {
        func at(_ draft: EditableProject) -> EditableProject.Service {
            draft.services.first { $0.uid == key } ?? EditableProject.Service(key: key)
        }
        func update(_ draft: inout EditableProject, _ change: (inout EditableProject.Service) -> Void) {
            if let index = draft.services.firstIndex(where: { $0.uid == key }) { change(&draft.services[index]) }
        }
        return [
            SheetField(id: "service-\(key)-name", binding: "services.*", title: "Service",
                       get: { at($0).key }, set: { draft, value in update(&draft) { $0.key = value } }),
            SheetField(id: "service-\(key)-path", binding: "services.*.path", title: "Folder", detail: "Absolute path",
                       get: { at($0).path }, set: { draft, value in update(&draft) { $0.path = value } }),
            SheetField(id: "service-\(key)-command", binding: "services.*.command", title: "Command",
                       get: { at($0).command }, set: { draft, value in update(&draft) { $0.command = value } }),
            SheetField(id: "service-\(key)-port", binding: "services.*.port", title: "Port",
                       get: { at($0).port }, set: { draft, value in update(&draft) { $0.port = value } }),
            SheetField(id: "service-\(key)-subdomain", binding: "services.*.subdomain", title: "Domain",
                       detail: "The address it answers on, such as digitap.eu or api.digitap.eu",
                       get: { at($0).subdomain }, set: { draft, value in update(&draft) { $0.subdomain = value } }),
            SheetField(id: "service-\(key)-node", binding: "services.*.node_version", title: "Node version",
                       detail: "Optional; runs the command through nvm", get: { at($0).nodeVersion },
                       set: { draft, value in update(&draft) { $0.nodeVersion = value } }),
            SheetField(id: "service-\(key)-env", binding: "services.*.env", title: "Environment",
                       detail: "KEY=value, one per line", multiline: true, get: { at($0).env },
                       set: { draft, value in update(&draft) { $0.env = value } }),
        ]
    }

    /// One URL's deploy: branch and env. `key` is the service uid; the YAML keys sit under that service.
    static func deploy(_ key: String) -> [SheetField] {
        func at(_ draft: EditableProject) -> EditableProject.Deploy {
            draft.services.first { $0.uid == key }?.deploy ?? EditableProject.Deploy()
        }
        func update(_ draft: inout EditableProject, _ change: (inout EditableProject.Deploy) -> Void) {
            guard let index = draft.services.firstIndex(where: { $0.uid == key }) else { return }
            var deploy = draft.services[index].deploy ?? EditableProject.Deploy()
            change(&deploy)
            draft.services[index].deploy = deploy
        }
        return [
            SheetField(id: "deploy-branch", binding: "services.*.deploy.branch", title: "Branch", detail: "Deploy runs only from this branch",
                       get: { at($0).branch }, set: { draft, value in update(&draft) { $0.branch = value } }),
            SheetField(id: "deploy-env", binding: "services.*.deploy.env", title: "Environment",
                       detail: "service: steps get the service env; none: a clean env",
                       get: { at($0).env }, set: { draft, value in update(&draft) { $0.env = value } }),
        ]
    }

    static func step(_ key: String, _ index: Int) -> [SheetField] {
        func at(_ draft: EditableProject) -> EditableProject.Step? {
            guard let steps = draft.services.first(where: { $0.uid == key })?.deploy?.steps, steps.indices.contains(index) else { return nil }
            return steps[index]
        }
        func update(_ draft: inout EditableProject, _ change: (inout EditableProject.Step) -> Void) {
            guard let s = draft.services.firstIndex(where: { $0.uid == key }),
                  draft.services[s].deploy?.steps.indices.contains(index) == true else { return }
            change(&draft.services[s].deploy!.steps[index])
        }
        return [
            SheetField(id: "step-\(index)-argv", binding: "services.*.deploy.steps.*.argv", title: "Step \(index + 1)",
                       detail: "Command and arguments, run in the repo", get: { at($0)?.argv ?? "" },
                       set: { draft, value in update(&draft) { $0.argv = value } }),
            SheetField(id: "step-\(index)-timeout", binding: "services.*.deploy.steps.*.timeout_s", title: "Timeout (s)",
                       get: { at($0)?.timeout ?? "" },
                       set: { draft, value in update(&draft) { $0.timeout = value } }),
        ]
    }

    /// The fields the open sheet shows, in order.
    static func fields(for sheet: SheetState) -> [SheetField] {
        switch sheet.kind {
        // Editing a project renames it; its services each have their own Edit. A new project starts with its first service.
        case .editProject:
            return project
        case .newProject:
            return project + sheet.draft.services.flatMap { service($0.uid) }
        case .newService, .editService:
            return service(sheet.serviceKey)
        case .deploy:
            let steps = sheet.draft.services.first { $0.uid == sheet.serviceKey }?.deploy?.steps ?? []
            return deploy(sheet.serviceKey) + steps.flatMap { step(sheet.serviceKey, $0.index) }
        }
    }
}

extension AppStore {
    /// A text binding into the open sheet's draft.
    func binding(_ field: SheetField) -> Binding<String> {
        Binding(get: { [weak self] in self?.openSheet.map { field.get($0.draft) } ?? "" },
                set: { [weak self] value in
                    guard var sheet = self?.openSheet else { return }
                    field.set(&sheet.draft, value)
                    self?.openSheet = sheet
                })
    }

    func addDeployStep() {
        guard var sheet = openSheet, let s = sheet.draft.services.firstIndex(where: { $0.uid == sheet.serviceKey }) else { return }
        var deploy = sheet.draft.services[s].deploy ?? EditableProject.Deploy()
        deploy.steps.append(EditableProject.Step(index: deploy.steps.count))
        sheet.draft.services[s].deploy = deploy
        self.openSheet = sheet
    }

    func saveInBackground() {
        Task { await saveSheet() }
    }
}

@MainActor
enum Format {
    /// The kit names its default look after Agencil, where it came from; in Run.dev it is the Run.dev look (QA F-15).
    static func lookTitle(_ look: Look) -> String { look == .agencil ? "Run.dev" : look.title }
    static func helperState(_ state: String?) -> String {
        switch state {
        case "current": "Installed"
        case "outdated": "Out of date: run rundev setup"
        case "missing": "Not installed: run rundev setup"
        default: "Not checked"
        }
    }
    static func mkcertState(_ installed: Bool?) -> String {
        switch installed {
        case .some(true): "Installed: browsers trust local HTTPS"
        case .some(false): "Not installed: browsers warn on local HTTPS"
        default: "Not checked"
        }
    }
    static func expiry(_ date: String?) -> String {
        guard let date, !date.isEmpty else { return "Expiry unreadable" }
        return "Expires \(date)"
    }
    /// Renders pin this so README images match on any machine; the app uses the user's locale.
    static var locale = Locale.current
    /// "13:42, 1 m 12 s": when a deploy started and how long it took; "running since 13:42" while it runs.
    static func deployWhen(_ deploy: DeployItem?) -> String {
        guard let deploy, let started = deploy.startedMs else { return "" }
        let at = time(started).prefix(5)
        if deploy.state == "running" { return "running since \(at)" }
        guard let ms = deploy.durationMs else { return String(at) }
        let seconds = ms / 1000
        return seconds >= 60 ? "\(at), \(seconds / 60) m \(seconds % 60) s" : "\(at), \(seconds) s"
    }

    static func cpu(_ permille: Int) -> String { String(format: "%.1f%%", Double(permille) / 10) }
    /// CPU and RAM of a running service; a stopped or crashed one has no process to measure.
    static func usage(_ service: ServiceItem) -> String {
        service.status == "running" ? "\(cpu(service.cpuPermille)) \(ram(service.rssBytes))" : "-"
    }
    static func ram(_ bytes: Int) -> String {
        bytes <= 0 ? "-" : Int64(bytes).formatted(.byteCount(style: .memory).locale(locale))
    }
    static func signal(_ status: String) -> Signal {
        switch status {
        case "running": .ok
        case "crashed", "failed": .crit
        case "starting", "restarting", "stopping": .warn
        default: .unknown
        }
    }
    static func color(_ status: String) -> Color { Theme.color(for: signal(status)) }
    /// One formatter for every log row: building one per row cost each render a formatter setup (perf audit #12).
    private static let timeFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateFormat = "HH:mm:ss"
        return formatter
    }()

    static func time(_ ms: Int) -> String {
        timeFormatter.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
}
