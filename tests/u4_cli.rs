mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

fn same_type(actual: &Value, example: &Value) {
    let matched = match example {
        Value::String(_) => actual.is_string(), Value::Number(_) => actual.as_u64().is_some(),
        Value::Bool(_) => actual.is_boolean(), Value::Array(_) => actual.is_array(),
        Value::Object(_) => actual.is_object(), Value::Null => false,
    };
    assert!(matched, "wrong type: {actual}; fixture example {example}");
}

fn protocol_values(value: &Value) {
    match value {
        Value::Null => panic!("null is forbidden in protocol messages"),
        Value::Number(_) => assert!(value.as_u64().is_some_and(|n| n <= 9_007_199_254_740_991),
            "protocol number must be a nonnegative safe integer: {value}"),
        Value::Object(object) => { for child in object.values() { protocol_values(child); } }
        Value::Array(array) => { for child in array { protocol_values(child); } }
        _ => {},
    }
}

// Acceptance: `rundev status --json` output validates against the `snapshot` fixture.
#[test]
fn status_json_validates_against_snapshot_fixture() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon(); lab.start();
    let out = lab.run("rundev", &["status", "--json"]); out.success();
    let actual = out.json(); let expected = fixture("daemon.snapshot.json");
    protocol_values(&actual);
    assert_eq!(actual["type"], "snapshot");
    // req is optional for the unsolicited initial snapshot; the CLI may use that snapshot.
    for key in ["seq", "daemon", "proxy", "clients", "projects", "actions"] { same_type(&actual[key], &expected[key]); }
    for (object, keys) in [("daemon", vec!["version", "pid", "started_ms"]), ("proxy", vec!["http_port", "https_port", "state"])] {
        for key in keys { same_type(&actual[object][key], &expected[object][key]); }
    }
    let projects = actual["projects"].as_array().unwrap(); assert_eq!(projects.len(), 1);
    let p = &projects[0]; let exemplar = &expected["projects"][0];
    for key in ["name", "domain", "revision", "config", "services"] { same_type(&p[key], &exemplar[key]); }
    assert_eq!(p["name"], "harbor"); assert!(p["revision"].as_str().unwrap().starts_with("sha256:"));
    let services = p["services"].as_array().unwrap(); assert_eq!(services.len(), 1);
    for key in ["name", "status", "pid", "port", "domain", "started_ms", "restarts"] {
        same_type(&services[0][key], &exemplar["services"][0][key]);
    }
    assert_eq!(services[0]["status"], "running");
}

// Acceptance: Every command exits non-zero with a JSON `error` when the daemon refuses an action.
#[test]
fn every_command_returns_nonzero_json_error_on_daemon_refusal() {
    let commands: &[&[&str]] = &[
        &["up", "harbor"], &["down", "harbor"], &["logs", "harbor/api"], &["status"], &["list"],
        &["remove", "harbor"], &["doctor"], &["clean"], &["setup"], &["deploy", "harbor"],
    ];
    for args in commands {
        let lab = Lab::new(); lab.seed_service();
        let peer = lab.spawn_command(lab.command_path(&lab.python()).arg(repo().join("tests/common/refusal.py")));
        poll(|| lab.config.join("rundev.sock").exists());
        let mut command = lab.command("rundev"); command.args(*args).arg("--json");
        // A TTY reaches deploy's protocol refusal path instead of its non-TTY guard.
        let (_master, slave) = common::terminal::pty_pair(); command.stdin(slave);
        let out = lab.run_command(&mut command);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", out.stderr);
        let error = out.json(); assert_eq!(error["type"], "error", "{args:?}");
        assert_eq!(error["code"], "refused", "{args:?}");
        assert_eq!(error["message"], "acceptance refusal", "{args:?}");
        lab.wait(peer).success();
    }
}

// Acceptance: `rundev shell` gets the env without any env value crossing the socket.
#[test]
fn shell_gets_env_without_env_values_crossing_socket() {
    let lab = Lab::new(); let mut config = lab.seed_service();
    let canary = format!("canary-shell-{}", now_ms()); lab.cloak(&canary);
    fs::write(lab.work.join(".env"), "DOTENV_ONLY=dotenv-canary\nMERGED=dotenv\n").unwrap();
    config["services"]["api"]["env"] = json!({"MERGED":"yaml", "YAML_ONLY":"literal"}); lab.write_config(&config);
    lab.daemon();
    let public = lab.config.join("rundev.sock"); let upstream = lab.config.join("upstream.sock");
    fs::rename(&public, &upstream).unwrap();
    let transcript = lab.root.join("socket-capture");
    lab.spawn_command(lab.command_path(&lab.python()).arg(repo().join("tests/common/relay.py"))
        .arg(&public).arg(&upstream).arg(&transcript));
    poll(|| public.exists());
    let watcher = lab.watch(&[]);
    let mut terminal = common::terminal::Terminal::open(&lab, &["shell", "harbor/api"]);
    terminal.send("printf 'SHELL_RESULT:%s:%s:%s:%s:%s\\n' \"$TEST_SECRET\" \"$DOTENV_ONLY\" \"$MERGED\" \"$YAML_ONLY\" \"$PWD\"\n");
    terminal.contains(&format!("SHELL_RESULT:{canary}:dotenv-canary:yaml:literal:{}", lab.work.display()));
    terminal.send("exit\n");
    assert!(!lab.text(watcher).contains(&canary)); assert!(!lab.text(watcher).contains("dotenv-canary"));
    assert!(!lab.snapshot().to_string().contains(&canary));
    let wire = fs::read_to_string(transcript).unwrap(); assert!(!wire.is_empty());
    assert!(!wire.contains(&canary)); assert!(!wire.contains("dotenv-canary"));
    lab.assert_secret_absent(&canary);
    // Literal YAML env is expressly permitted on the wire by the protocol.
}
