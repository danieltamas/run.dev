mod common;
use common::*;
use serde_json::json;
use std::collections::BTreeSet;

// Acceptance: After a screen lock, the next service start runs `cloak export` again.
#[test]
fn screen_lock_forces_next_start_to_export_cloak_again() {
    let lab = Lab::new(); lab.seed_service(); lab.cloak("acceptance-lock-secret");
    std::fs::write(lab.config.join("config.yaml"), "remember_cloak_unlock: true\n").unwrap();
    lab.daemon(); lab.start();
    let first = lab.stats()["cloak_exports"].as_u64().unwrap();
    assert!(first > 0, "first start must exercise the fake Cloak vault");
    lab.service_action("stop").success(); lab.service_state("stopped");
    lab.request(json!({"type":"test_event","event":"screen_lock"})).success();
    lab.start();
    assert_eq!(lab.stats()["cloak_exports"].as_u64().unwrap(), first + 1);
}

// Acceptance: `open rundev://...` with any action word changes no service state.
#[test]
fn action_words_in_urls_change_no_service_state() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon(); lab.start();
    let before = lab.project(); let actions = lab.action_records(); assert!(!actions.is_empty());
    for word in ["start", "stop", "restart", "start_project", "stop_project", "stop_all", "fix", "diagnose",
        "remove_project", "clean", "setup_check", "deploy", "deploy_prepare", "deploy_confirm", "preview", "preview_stop"] {
        for url in [format!("rundev://{word}/harbor/api"), format!("rundev://project/harbor?action={word}"),
            format!("rundev://service/harbor/api?action={word}"), format!("rundev://tab/{word}")] {
            let out = lab.run("RunDev", &["--handle-url", &url]);
            // Invalid navigation may be rejected. It must still be a normal process exit.
            assert!(out.status.code().is_some(), "app terminated by signal");
            assert_eq!(lab.project(), before, "URL changed state: {url}");
            assert_eq!(lab.action_records(), actions, "URL dispatched action: {url}");
        }
    }
}

// Acceptance: 2 previews of 1 project on 2 branches run at the same time on different ports.
#[test]
fn two_branch_previews_run_together_on_different_ports() {
    let lab = Lab::new(); lab.deploy_repo("#!/bin/sh\nexit 0\n", 1); lab.daemon();
    let mut ports = BTreeSet::new(); let mut domains = vec![];
    for branch in ["preview-one", "preview-two"] {
        let worktree = lab.root.join(branch);
        lab.git(&["worktree", "add", "-b", branch, worktree.to_str().unwrap()]).success();
        let watcher = lab.watch(&[]);
        let out = lab.action("preview", json!({"project":"harbor"}), json!({"path":worktree,"branch":branch}), &format!("preview:harbor/{branch}"));
        out.success();
        let mut action = out.json()["action"].clone();
        if action["state"] == "running" {
            action = lab.event(watcher, |m| m["kind"] == "action" && m["action"]["id"] == format!("preview:harbor/{branch}") && m["action"]["state"] == "done")["msg"]["action"].clone();
        }
        assert_eq!(action["state"], "done");
        assert_eq!(action["result"]["domain"], format!("{branch}.harbor.local"));
        let services = action["result"]["services"].as_array().unwrap(); assert_eq!(services.len(), 1);
        let port = services[0]["port"].as_u64().unwrap();
        assert!(port > 0 && port <= 65535 && ![1111, 1112].contains(&port)); assert!(ports.insert(port));
        domains.push(format!("http://127.0.0.1:{port}/"));
    }
    // Check both after the second preview starts, so replacing the first cannot pass.
    for url in domains {
        let out = lab.run_command(lab.command_path(std::path::Path::new("/usr/bin/curl"))
            .args(["--fail", "--silent", "--max-time", "2", "--noproxy", "*", &url]));
        out.success(); assert_eq!(out.stdout, "acceptance-service");
    }
}
