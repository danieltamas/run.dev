import Foundation
import XCTest

final class U9Tests: XCTestCase {
    // Acceptance: Every control in a row measures 28 pt within 0.5 pt.
    func test_every_row_control_measures_28_pt_within_half_point() throws {
        let lab = try AppLab(); let renders = try lab.renders()
        for look in looks {
            var count = 0
            for tab in tabs {
                let shot = try render(renders, look, "panel-" + tab)
                let controls = try XCTUnwrap(shot["controls"] as? [[String: Any]])
                for control in controls where control["row"] as? String != nil {
                    let frame = try XCTUnwrap(control["frame"] as? [String: Any])
                    // The shared control dimension is height; text pills may be wider.
                    XCTAssertEqual(try number(frame, "h"), 28, accuracy: 0.5)
                    count += 1
                }
            }
            XCTAssertGreaterThan(count, 0, "no row controls in \(look)")
        }
    }

    // Acceptance: A 48-character project name, a 60-character domain and a 120-character reason fit at 404 pt.
    func test_long_project_domain_and_reason_fit_at_404_pt() throws {
        let lab = try AppLab(); let renders = try lab.renders(stress: true)
        for look in looks {
            for tab in tabs {
                let shot = try render(renders, look, "panel-" + tab)
                XCTAssertEqual(try number(shot, "width_pt"), 404)
                XCTAssertEqual(shot["overflow_x"] as? Bool, false)
                let texts = try XCTUnwrap(shot["texts"] as? [[String: Any]])
                XCTAssertFalse(texts.isEmpty, "stress render contains no text")
                for text in texts { XCTAssertNotNil(text["truncated"] as? Bool) }
                let controls = try XCTUnwrap(shot["controls"] as? [[String: Any]])
                for control in controls {
                    let frame = try XCTUnwrap(control["frame"] as? [String: Any])
                    XCTAssertGreaterThanOrEqual(try number(frame, "x"), 0)
                    XCTAssertLessThanOrEqual(try number(frame, "x") + number(frame, "w"), 404)
                }
            }
        }
    }

    // Acceptance: A second Deploy press while a deploy runs starts nothing.
    func test_second_deploy_press_while_running_starts_nothing() throws {
        let lab = try AppLab(); let started = try lab.slowDeploy(); try lab.daemon()
        let press = ["press": "deploy", "row": "service:harbor/api"]
        let job = try lab.replay([press, press, ["wait_for_file": started.path], press])
        let result = try lab.finish(job)
        let steps = try XCTUnwrap(result["steps"] as? [[String: Any]])
        XCTAssertEqual(steps.count, 4)
        let actions = try lab.actions()
        let confirms = actions.filter { $0["action"] as? String == "deploy_confirm" }
        XCTAssertEqual(confirms.count, 1, "third press dispatched another deploy confirmation")
        XCTAssertEqual(confirms.first?["client"] as? String, "app")
        XCTAssertEqual((confirms.first?["target"] as? [String: Any])?["project"] as? String, "harbor")
        XCTAssertEqual((confirms.first?["target"] as? [String: Any])?["service"] as? String, "api")
        XCTAssertEqual(try String(contentsOf: started, encoding: .utf8), "started\n")
        let projects = try XCTUnwrap(lab.snapshot()["projects"] as? [[String: Any]])
        let project = try XCTUnwrap(projects.first { $0["name"] as? String == "harbor" })
        let services = try XCTUnwrap(project["services"] as? [[String: Any]])
        let service = try XCTUnwrap(services.first { $0["name"] as? String == "api" })
        XCTAssertEqual((service["deploy"] as? [String: Any])?["state"] as? String, "running")
    }

    // Acceptance: Every empty and waiting state renders in every look.
    func test_every_empty_and_waiting_state_renders_in_every_look() throws {
        let lab = try AppLab(); let renders = try lab.renders()
        for look in looks {
            for tab in tabs {
                for state in ["empty", "waiting"] {
                    _ = try render(renders, look, "panel-" + tab + "-" + state)
                }
            }
        }
    }
}
