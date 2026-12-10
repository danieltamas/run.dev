mod common;
use common::*;
use serde_json::json;
use std::fs;

// Acceptance: With the daemon running and no client, `curl -k https://<domain>` reaches the service.
#[test]
fn daemon_without_clients_keeps_https_service_reachable() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon(); lab.start();
    lab.reachable();
}

// Acceptance: Quitting every client leaves every service and domain reachable.
#[test]
fn quitting_every_client_leaves_services_and_domains_reachable() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon();
    let clients: Vec<_> = ["tui", "app", "cli"].iter().map(|name| {
        lab.spawn_command(lab.command("rundev-probe").args(["--client", name, "watch", "--timeout-ms", "9000"]))
    }).collect();
    poll(|| {
        let snapshot = lab.snapshot();
        ["tui", "app", "cli"].iter().all(|name| snapshot["clients"].as_array().unwrap().iter().any(|c| c["name"] == *name))
    });
    lab.start(); let pid = lab.service()["pid"].clone();
    for client in clients { lab.stop(client); }
    poll(|| lab.snapshot()["clients"].as_array().unwrap().iter().all(|c| c["name"] == "probe"));
    assert_eq!(lab.service()["pid"], pid); lab.reachable();
}

// Acceptance: A second `rundev daemon` exits non-zero and leaves the first one untouched.
#[test]
fn second_daemon_exits_nonzero_and_leaves_first_untouched() {
    let lab = Lab::new(); lab.seed_service(); let daemon = lab.daemon(); lab.start();
    let before = lab.service();
    let second = lab.run("rundev", &["daemon"]);
    assert_eq!(second.status.code(), Some(1));
    assert!(second.stderr.contains(&format!("rundev daemon is already running (pid {})", lab.pid(daemon))));
    assert_eq!(lab.snapshot()["daemon"]["pid"], lab.pid(daemon));
    assert_eq!(lab.service()["pid"], before["pid"]); lab.reachable();
}

// Acceptance: A process that holds port 1111 blocks the start, and the message names the process.
#[test]
fn held_proxy_port_blocks_start_and_names_holder() {
    let lab = Lab::new();
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    assert!(![1111, 1112].contains(&port));
    lab.set("RUNDEV_HTTP_PORT", port);
    let holder = lab.run_command(lab.command_path(std::path::Path::new("/bin/ps"))
        .args(["-p", &std::process::id().to_string(), "-o", "comm="]));
    holder.success();
    let name = std::path::Path::new(holder.stdout.trim()).file_name().unwrap().to_str().unwrap();
    let out = lab.run("rundev", &["daemon"]);
    assert_eq!(out.status.code(), Some(1));
    let message = out.stderr.lines().find(|line| line.starts_with(&format!("port {port} is held by ")))
        .expect("missing held-port diagnostic");
    assert!(message.contains(name), "holder name missing: {message}");
    assert!(message.ends_with(&format!("(pid {})", std::process::id())));
    // Keep ownership of the socket until after the daemon has refused to start.
    drop(held);
}

// Acceptance: A hand edit to a project YAML made between 2 daemon writes is kept.
#[test]
fn hand_edit_between_daemon_writes_is_kept() {
    let lab = Lab::new(); let config = lab.seed_service(); lab.daemon();
    let revision = lab.project()["revision"].as_str().unwrap().to_string();
    lab.edit(&revision, config).success();
    let mut edited = lab.project()["config"].clone();
    edited["services"]["api"]["env"] = json!({"HAND_EDIT":"must-survive"});
    lab.write_config(&edited);
    poll(|| lab.project()["config"]["services"]["api"]["env"]["HAND_EDIT"] == "must-survive");
    let current = lab.project();
    let mut next = current["config"].clone(); next["domain"] = json!("renamed.local");
    lab.edit(current["revision"].as_str().unwrap(), next).success();
    let actual: serde_json::Value = serde_yaml::from_slice(&fs::read(lab.config.join("projects/harbor.yaml")).unwrap()).unwrap();
    assert_eq!(actual["services"]["api"]["env"]["HAND_EDIT"], "must-survive");
    assert_eq!(actual["domain"], "renamed.local");
}

// Acceptance: Started by launchd with `PATH=/usr/bin:/bin`, the daemon starts a service whose command and Cloak
// binary live in `~/.cargo/bin` and `/opt/homebrew/bin`.
#[test]
fn launchd_path_finds_service_command_and_cloak() {
    let lab = Lab::new(); let mut config = lab.seed_service();
    let canary = format!("canary-launchd-{}", now_ms()); lab.cloak(&canary);
    let command = lab.home.join(".cargo/bin/acceptance-serve");
    let python = lab.python();
    lab.script(&command, &format!("#!/bin/sh\n[ \"$TEST_SECRET\" = '{canary}' ] || exit 91\nexec '{}' '{}'\n", python.display(), lab.work.join("serve.py").display()));
    config["services"]["api"]["command"] = json!("acceptance-serve"); lab.write_config(&config);
    // command_path uses env_clear and PATH=/usr/bin:/bin. RUNDEV_TOOL_DIRS replaces
    // /opt/homebrew/bin with this test's private directory, as specified by the seam.
    lab.daemon(); lab.start(); lab.reachable();
    assert!(lab.stats()["cloak_exports"].as_u64().unwrap() > 0);
    lab.assert_secret_absent(&canary);
}
