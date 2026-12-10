mod common;
use common::*;
use serde_json::json;
use std::fs;
use std::path::Path;

// Acceptance: A connection from another uid is closed before any message.
#[test]
fn other_uid_connection_is_closed_before_any_message() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let normal = Lab::new(); normal.daemon();
    let hello = normal.run("rundev-probe", &["hello"]); hello.success();
    assert_eq!(hello.json()["type"], "hello");
    assert_eq!(hello.json()["protocol"]["major"], 1);

    let lab = Lab::new(); lab.set("RUNDEV_TEST_FOREIGN_PEER", "1");
    lab.spawn_command(lab.command("rundev").arg("daemon"));
    let socket = lab.config.join("rundev.sock");
    poll(|| socket.exists());
    let mut peer = UnixStream::connect(socket).expect("must reach daemon, not fail at filesystem permissions");
    peer.set_read_timeout(Some(std::time::Duration::from_secs(1))).unwrap();
    // A valid handshake prevents an idle-connection timeout from masquerading as rejection.
    let hello = json!({"type":"hello","protocol":{"major":1,"minor":0},
        "client":"probe","version":"0.4.0","pid":std::process::id()});
    if let Err(error) = peer.write_all(format!("{hello}\n").as_bytes()) {
        assert!(matches!(error.kind(), std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset));
    }
    match peer.read(&mut [0u8; 1]) {
        Ok(0) => (),
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => (),
        other => panic!("foreign peer must close before any byte, not time out: {other:?}"),
    }
}

// Acceptance: Every fixture decodes and re-encodes to the same JSON in Rust and in Swift.
#[test]
fn every_fixture_roundtrips_identically_in_rust_and_swift() {
    let lab = Lab::new();
    let mut files: Vec<_> = fs::read_dir(repo().join("protocol/fixtures")).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort(); assert!(!files.is_empty(), "no protocol fixtures");
    for file in files {
        let expected: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        for (binary, flag) in [("rundev-probe", "roundtrip"), ("RunDev", "--protocol-roundtrip")] {
            let out = lab.run(binary, &[flag, file.to_str().unwrap()]); out.success();
            assert_eq!(out.json(), expected, "{}: {binary}", file.display());
        }
    }
}

// Acceptance: 2 actions with the same id start 1 operation.
#[test]
fn two_actions_with_same_id_start_one_operation() {
    let lab = Lab::new(); lab.fifo(); lab.deploy_repo(&lab.blocking_step(), 9); lab.daemon();
    let token = lab.token()["token"].clone();
    let first = lab.confirm(token.clone()); first.success();
    poll(|| lab.root.join("steps").exists());
    let second = lab.confirm(token); second.success();
    assert_eq!(first.json()["action"]["existing"], false);
    assert_eq!(second.json()["action"]["existing"], true);
    assert_eq!(second.json()["action"]["id"], first.json()["action"]["id"]);
    assert_eq!(second.json()["action"]["started_ms"], first.json()["action"]["started_ms"]);
    assert_eq!(second.json()["action"]["state"], "running");
    assert_eq!(fs::read_to_string(lab.root.join("steps")).unwrap().lines().count(), 1);
}

// Acceptance: An edit with an old revision returns `stale` and changes nothing.
#[test]
fn old_revision_returns_stale_and_changes_nothing() {
    let lab = Lab::new(); let mut config = lab.seed_service(); lab.daemon();
    let old = lab.project()["revision"].as_str().unwrap().to_string();
    config["services"]["api"]["env"] = json!({"HAND_EDIT":"new-value"}); lab.write_config(&config);
    let path = lab.config.join("projects/harbor.yaml"); let before = fs::read(&path).unwrap();
    let mut rejected = config.clone(); rejected["domain"] = json!("must-not-save.local");
    let out = lab.edit(&old, rejected); assert_eq!(out.status.code(), Some(1));
    let reply = out.json(); assert_eq!(reply["code"], "stale"); assert_eq!(reply["snapshot"]["type"], "snapshot");
    let current = reply["snapshot"]["projects"].as_array().unwrap().iter().find(|p| p["name"] == "harbor").unwrap();
    assert_eq!(current["config"], config); assert_ne!(current["revision"], old);
    assert_eq!(fs::read(path).unwrap(), before);
}

fn assert_no_canary(path: &Path, canary: &[u8]) {
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() { assert_no_canary(&path, canary); }
        if meta.is_file() {
            let bytes = fs::read(&path).unwrap();
            assert!(!bytes.windows(canary.len()).any(|w| w == canary), "secret persisted in {}", path.display());
        }
    }
}

// Acceptance: No socket message, file or log line contains a value from a test Cloak vault.
#[test]
fn cloak_value_never_appears_in_socket_files_or_logs() {
    let lab = Lab::new(); lab.seed_service();
    let canary = format!("canary-vault-{}", now_ms()); lab.cloak(&canary);
    let script = lab.work.join("serve.py");
    let original = fs::read_to_string(&script).unwrap();
    fs::write(&script, format!("import os\nprint(os.environ.get('TEST_SECRET', 'MISSING'), flush=True)\nprint('secret-output-complete', flush=True)\n{original}")).unwrap();
    lab.daemon(); let watcher = lab.watch(&["logs:service:harbor/api", "resources"]); lab.start();
    lab.event(watcher, |m| m["kind"] == "log" && m.to_string().contains("secret-output-complete"));
    assert!(lab.stats()["cloak_exports"].as_u64().unwrap() > 0, "test vault was never read");
    let logs = lab.request(json!({"type":"get_logs","source":"service:harbor/api","tail":200})); logs.success();
    assert!(!logs.json()["lines"].as_array().unwrap().is_empty());
    assert!(!logs.stdout.contains(&canary)); assert!(!lab.snapshot().to_string().contains(&canary));
    assert!(!lab.text(watcher).contains(&canary));
    assert_no_canary(&lab.config, canary.as_bytes());
    // Inputs (the fake vault script) are intentionally excluded; all captured binary output is checked.
    for entry in fs::read_dir(&lab.root).unwrap() {
        let entry = entry.unwrap(); let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("out-") || name.starts_with("err-") || name == "actions.jsonl" {
            assert!(!fs::read_to_string(entry.path()).unwrap().contains(&canary), "secret in {name}");
        }
    }
}
