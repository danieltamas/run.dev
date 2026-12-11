// `RunDev --replay <file>` (docs/PROTOCOL.md "Interaction seams"): connects to the daemon as the app, runs
// presses and field edits through the same store methods the views call, prints one result per step.
import Foundation

@MainActor
enum ReplayCommand {
    static func run(_ path: String) async -> Int32 {
        guard let data = FileManager.default.contents(atPath: path),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let steps = object["steps"] as? [[String: Any]] else {
            FileHandle.standardError.write(Data("replay: cannot read \(path)\n".utf8))
            return 2
        }
        let store = AppStore()
        await store.start()
        let ready = Date().addingTimeInterval(10)
        while store.waiting && Date() < ready { try? await Task.sleep(for: .milliseconds(10)) }
        if store.waiting {
            FileHandle.standardError.write(Data("replay: no snapshot from the daemon: \(store.connectionProblem ?? "")\n".utf8))
            return 1
        }
        var results: [[String: Any]] = []
        for step in steps {
            results.append(await perform(step, store))
        }
        let output = (try? JSONSerialization.data(withJSONObject: ["steps": results], options: [.sortedKeys])) ?? Data("{}".utf8)
        FileHandle.standardOutput.write(output)
        FileHandle.standardOutput.write(Data("\n".utf8))
        return 0
    }

    private static func perform(_ step: [String: Any], _ store: AppStore) async -> [String: Any] {
        let row = step["row"] as? String ?? ""
        let project = row.hasPrefix("project:") ? String(row.dropFirst("project:".count)) : ""
        // Deploy controls sit on a URL's row (`service:<project>/<service>`): each URL is its own repo.
        let service = row.hasPrefix("service:") ? store.services.first { $0.row == row } : nil
        var title: String?
        if let control = step["press"] as? String {
            switch control {
            case "deploy":
                if let service {
                    await store.deployPress(service.id)
                    title = store.service(service.id).map(store.deployTitle)
                }
            case "edit": store.openEditProject(project)
            case "edit-deploy": if let service { store.openDeploy(service.project, service.name) }
            case "new-project": store.openNewProject()
            case "new-service": store.openNewService(project)
            case "save": await store.saveSheet()
            case "cancel": store.closeSheet()
            case "add-step": store.addDeployStep()
            default:
                if row.hasPrefix("service:"), let service = store.services.first(where: { $0.row == row }) {
                    if control == "diagnose" { await store.diagnose(service) } else { await store.serviceAction(control, service) }
                }
            }
        } else if let control = step["set"] as? String, let sheet = store.openSheet {
            let value = (step["value"] as? String) ?? (step["value"] as? NSNumber)?.stringValue ?? ""
            if let field = SheetFields.fields(for: sheet).first(where: { $0.id == control }) {
                store.binding(field).wrappedValue = value
            }
        } else if let ms = step["wait_ms"] as? Int {
            try? await Task.sleep(for: .milliseconds(min(ms, 10_000)))
        } else if let file = step["wait_for_file"] as? String {
            let deadline = Date().addingTimeInterval(10)
            while !FileManager.default.fileExists(atPath: file) && Date() < deadline {
                try? await Task.sleep(for: .milliseconds(10))
            }
        } else if let file = step["signal_file"] as? String {
            FileManager.default.createFile(atPath: file, contents: Data())
        }
        var result: [String: Any] = ["sheet": store.openSheet?.id ?? NSNull(), "banner": store.banner ?? NSNull()]
        if let title { result["title"] = title }
        return result
    }
}
