import Foundation
import XCTest

final class U10Tests: XCTestCase {
    // Acceptance: Every key of the project YAML schema maps to a control in Projects or Deploy.
    func test_every_yaml_key_maps_to_projects_or_deploy_control() throws {
        let lab = try AppLab(); let renders = try lab.renders()
        // Leaf keys from the public Project config and revision schema, not product internals.
        let required: Set<String> = ["name", "services.*.path", "services.*.command",
            "services.*.port", "services.*.subdomain", "services.*.env", "services.*.node_version",
            "services.*.deploy.branch", "services.*.deploy.env", "services.*.deploy.steps.*.argv", "services.*.deploy.steps.*.timeout_s"]
        for look in looks {
            var bindings = Set<String>()
            for screen in ["settings-projects", "settings-deploy", "sheet-new-project", "sheet-new-service", "sheet-deploy"] {
                let shot = try render(renders, look, screen)
                let controls = try XCTUnwrap(shot["controls"] as? [[String: Any]])
                XCTAssertFalse(controls.isEmpty)
                bindings.formUnion(controls.compactMap { $0["binding"] as? String })
            }
            XCTAssertTrue(required.isSubset(of: bindings), "\(look) missing bindings: \(required.subtracting(bindings).sorted())")
        }
    }

    // Acceptance: A save with a stale revision shows "changed in the terminal dashboard, reloaded" and keeps the sheet
    // open.
    func test_stale_save_shows_reloaded_message_and_keeps_sheet_open() throws {
        let lab = try AppLab(); let renders = try lab.renders()
        for look in looks {
            let shot = try render(renders, look, "sheet-new-project-stale")
            let texts = try XCTUnwrap(shot["texts"] as? [[String: Any]])
            XCTAssertTrue(texts.contains { $0["value"] as? String == "changed in the terminal dashboard, reloaded" })
            let sheet = try XCTUnwrap(shot["sheet"] as? String)
            XCTAssertFalse(sheet.isEmpty)
        }
        let shot = try render(renders, "rundev", "sheet-new-project")
        let controls = try XCTUnwrap(shot["controls"] as? [[String: Any]])
        let nameControl = try XCTUnwrap(controls.first { $0["binding"] as? String == "name" })
        let nameID = try XCTUnwrap(nameControl["id"] as? String)
        let configPath = try lab.seedProject()
        try lab.daemon()
        let opened = lab.root.appendingPathComponent("A")
        let edited = lab.root.appendingPathComponent("B")
        let job = try lab.replay([
            ["press": "edit", "row": "project:harbor"],
            ["signal_file": opened.path],
            ["wait_for_file": edited.path],
            ["set": nameID, "row": "project:harbor", "value": "harbor-renamed"],
            ["press": "save", "row": "project:harbor"]
        ])
        try lab.poll {
            try require(job.process.isRunning, "replay exited before the edit barrier")
            return FileManager.default.fileExists(atPath: opened.path)
        }
        var config = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: configPath)) as? [String: Any])
        config["domain"] = "terminal-harbor.local"
        try lab.writeJSON(config, to: configPath)
        let handEdit = try Data(contentsOf: configPath)
        try Data().write(to: edited, options: .atomic)
        let result = try lab.finish(job)
        let steps = try XCTUnwrap(result["steps"] as? [[String: Any]])
        try require(steps.count == 5, "expected one result for each of the five replay steps")
        let save = steps[4]
        XCTAssertEqual(save["banner"] as? String, "changed in the terminal dashboard, reloaded")
        let sheet = try XCTUnwrap(save["sheet"] as? String)
        XCTAssertFalse(sheet.isEmpty)
        XCTAssertEqual(try Data(contentsOf: configPath), handEdit, "stale save overwrote the hand edit")
    }

    // Acceptance: Every pane and sheet renders at 760 x 540 without horizontal scroll.
    func test_every_pane_and_sheet_renders_760_by_540_without_horizontal_scroll() throws {
        let lab = try AppLab(); let renders = try lab.renders()
        for look in looks {
            for screen in panes.map({ "settings-" + $0 }) + sheets {
                let shot = try render(renders, look, screen)
                XCTAssertEqual(try number(shot, "width_pt"), 760)
                XCTAssertEqual(try number(shot, "height_pt"), 540)
                XCTAssertEqual(shot["overflow_x"] as? Bool, false)
            }
        }
    }
}
