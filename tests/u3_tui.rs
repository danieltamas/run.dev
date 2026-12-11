mod common;
use common::*;
use common::terminal::Terminal;
use serde_json::Value;
use std::fs;

fn tui_actions(lab: &Lab) -> Vec<Value> {
    lab.action_records().into_iter().filter(|a| a["client"] == "tui").collect()
}

// Acceptance: Every key in README "Keyboard Shortcuts" produces the same daemon action as before the change.
#[test]
fn every_readme_shortcut_preserves_its_daemon_action() {
    for (keys, action) in [("s", "start"), ("x", "stop"), ("r", "restart"),
        ("f", "fix"), ("/why did api fail?\r", "diagnose"), ("Q", "stop_all")] {
        let lab = Lab::new(); lab.seed_service();
        if action == "fix" {
            fs::write(lab.work.join("serve.py"), "import sys\nprint('SyntaxError: acceptance crash', file=sys.stderr, flush=True)\nsys.exit(1)\n").unwrap();
        }
        lab.daemon();
        if action == "fix" { lab.service_action("start").success(); lab.service_state("crashed"); }
        if ["stop", "restart", "stop_all"].contains(&action) { lab.start(); }
        let mut tui = Terminal::open(&lab, &[]); tui.contains("harbor");
        // Start collapsed; exercise expand, collapse, down, up, then select api.
        tui.send("\rjk\r\rj");
        tui.send(keys);
        poll(|| { tui.read(); !tui_actions(&lab).is_empty() });
        if action == "stop_all" { tui.exited(); } else { tui.quit_leaving_running(); }
        let actions = tui_actions(&lab);
        assert_eq!(actions.len(), 1, "unexpected action for {keys:?}: {actions:?}");
        assert_eq!(actions[0]["action"], action);
        if action != "stop_all" {
            assert_eq!(actions[0]["target"]["project"], "harbor");
            assert_eq!(actions[0]["target"]["service"], "api");
        }
    }

    let lab = Lab::new(); lab.seed_service();
    let service = lab.work.join("serve.py");
    fs::write(&service, format!("print('clipboard-acceptance-marker', flush=True)\n{}", fs::read_to_string(&service).unwrap())).unwrap();
    lab.daemon(); lab.start();
    poll(|| lab.request(serde_json::json!({"type":"get_logs","source":"service:harbor/api","tail":100}))
        .stdout.contains("clipboard-acceptance-marker"));
    let before_local_keys = lab.action_records();
    let mut tui = Terminal::open(&lab, &[]); tui.contains("harbor");
    tui.send("\rjll");
    for key in ["c", "y"] {
        let clipboard = lab.config.join("clipboard.txt");
        let _ = fs::remove_file(&clipboard);
        tui.send(key);
        poll(|| { tui.read(); fs::read_to_string(&clipboard).unwrap_or_default().contains("clipboard-acceptance-marker") });
    }
    tui.send("a\u{1b}q\u{1b}");
    tui.quit_leaving_running();
    assert_eq!(lab.action_records(), before_local_keys, "local keys must not dispatch actions");

    let lab = Lab::new(); lab.deploy_repo("#!/bin/sh\nexit 0\n", 1); lab.daemon();
    let mut tui = Terminal::open(&lab, &[]); tui.contains("harbor"); tui.send("d");
    poll(|| { tui.read(); tui_actions(&lab).iter().any(|a| a["action"] == "deploy_prepare") });
    tui.contains("main"); tui.send("d");
    poll(|| { tui.read(); tui_actions(&lab).iter().any(|a| a["action"] == "deploy_confirm") });
    tui.quit_leaving_running();
    let actions = tui_actions(&lab);
    assert_eq!(actions.iter().map(|a| a["action"].as_str().unwrap()).collect::<Vec<_>>(),
        ["deploy_prepare", "deploy_confirm"]);
    for action in actions {
        assert_eq!(action["target"]["project"], "harbor");
        assert_eq!(action["target"]["service"], "api");
    }
}

// Acceptance: A service started by another client appears in the TUI in under 100 ms.
#[test]
fn other_client_service_start_appears_in_tui_under_100_ms() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon();
    let frames = lab.root.join("frames.jsonl");
    lab.set("RUNDEV_TUI_FRAME_LOG", frames.to_str().unwrap());
    let mut tui = Terminal::open(&lab, &[]); tui.contains("harbor");
    tui.send("\rj");
    let frame_with_status = |status: &str| -> Option<Value> {
        fs::read_to_string(&frames).unwrap_or_default().lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|frame| frame["services"].as_array().unwrap().iter()
                .any(|s| s["id"] == "harbor/api" && s["status"] == status))
    };
    poll(|| { tui.read(); frame_with_status("stopped").is_some() });
    // Capture immediately before the probe sends start. This conservatively includes probe launch.
    let sent_ms = now_ms(); lab.service_action("start").success();
    let mut painted = None;
    poll(|| { tui.read(); painted = frame_with_status("running"); painted.is_some() });
    let painted_ms = painted.unwrap()["ts_ms"].as_u64().unwrap();
    assert!(painted_ms >= sent_ms && painted_ms - sent_ms < 100,
        "TUI start paint took {} ms", painted_ms.saturating_sub(sent_ms));
}

// Acceptance: Quit with "leave running" keeps every service and domain reachable.
#[test]
fn quit_leaving_running_preserves_every_service_and_domain() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon(); lab.start();
    let before = lab.service(); let actions = lab.action_records();
    let mut tui = Terminal::open(&lab, &[]); tui.contains("harbor");
    tui.quit_leaving_running();
    assert_eq!(lab.service()["pid"], before["pid"]);
    assert_eq!(lab.service()["status"], "running");
    assert_eq!(lab.action_records(), actions);
    lab.reachable();
}
