import Foundation
import XCTest

final class U8Tests: XCTestCase {
    // Acceptance: The panel renders exactly 404 pt wide in every look.
    func test_panel_renders_exactly_404_pt_wide_in_every_look() throws {
        let lab = try AppLab(); let renders = try lab.renders()
        for look in looks {
            for tab in tabs {
                for suffix in ["", "-empty", "-waiting"] {
                    let shot = try render(renders, look, "panel-" + tab + suffix)
                    XCTAssertEqual(try number(shot, "width_pt"), 404)
                }
            }
        }
    }

    // Acceptance: About shows the version line and the standing against the latest release.
    func test_about_shows_version_and_latest_release_standing() throws {
        let lab = try AppLab()
        let initial = try lab.run("RunDev", ["--about-json"])
        let version = try XCTUnwrap(initial["version"] as? String)
        XCTAssertFalse(version.isEmpty)
        lab.environment["RUNDEV_LATEST_RELEASE"] = "v" + version
        XCTAssertEqual(try lab.run("RunDev", ["--about-json"])["standing"] as? String, "latest")
        let parts = version.split(separator: ".")
        let major = try XCTUnwrap(parts.first.flatMap { Int($0) })
        lab.environment["RUNDEV_LATEST_RELEASE"] = "v\(major + 1).0.0"
        let behind = try lab.run("RunDev", ["--about-json"])
        XCTAssertEqual(behind["version"] as? String, version)
        XCTAssertEqual(behind["standing"] as? String, "behind")
        let renders = try lab.renders()
        for look in looks { _ = try render(renders, look, "about") }
    }

    // Acceptance: Update is not offered when the app runs from outside the 2 install folders.
    func test_update_not_offered_outside_two_install_folders() throws {
        let lab = try AppLab()
        let info = try lab.run("RunDev", ["--about-json"])
        let version = try XCTUnwrap(info["version"] as? String)
        let major = try XCTUnwrap(version.split(separator: ".").first.flatMap { Int($0) })
        lab.environment["RUNDEV_LATEST_RELEASE"] = "v\(major + 1).0.0"
        for path in [lab.root.path + "/Downloads/RunDev.app", "/ApplicationsElsewhere/RunDev.app",
                     lab.environment["HOME"]! + "/ApplicationsElsewhere/RunDev.app", "/tmp/RunDev.app"] {
            lab.environment["RUNDEV_APP_PATH_OVERRIDE"] = path
            let about = try lab.run("RunDev", ["--about-json"])
            XCTAssertEqual(about["standing"] as? String, "behind")
            XCTAssertEqual(about["update_offered"] as? Bool, false, path)
        }
        for path in ["/Applications/RunDev.app", lab.environment["HOME"]! + "/Applications/RunDev.app"] {
            lab.environment["RUNDEV_APP_PATH_OVERRIDE"] = path
            XCTAssertEqual(try lab.run("RunDev", ["--about-json"])["update_offered"] as? Bool, true, path)
        }
    }
}
