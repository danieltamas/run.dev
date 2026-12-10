mod common;
use common::*;
use std::time::{Duration, Instant};

// Acceptance: With no `resources` subscriber, the daemon makes 0 process scans in 60 s.
#[test]
fn no_resource_subscriber_means_zero_process_scans() {
    let lab = Lab::new(); lab.set("RUNDEV_SCAN_INTERVAL_MS", 2); lab.seed_service(); lab.daemon(); lab.start();
    let before = lab.stats()["process_scans"].as_u64().unwrap();
    assert_eq!(before, 0);
    // Compress sixty scan opportunities to 120 ms through the documented scan seam.
    let until = Instant::now() + Duration::from_millis(120);
    poll(|| { assert_eq!(lab.stats()["process_scans"], before); Instant::now() >= until });
    // Positive control: prove that the scan counter and seam actually work.
    let watcher = lab.watch(&["resources"]);
    lab.event(watcher, |m| m["kind"] == "resources");
    assert!(lab.stats()["process_scans"].as_u64().unwrap() > before);
}

// Acceptance: A service killed with `kill -9` shows as crashed in under 500 ms.
#[test]
fn sigkill_service_is_reported_crashed_under_500_ms() {
    let lab = Lab::new(); lab.seed_service(); lab.daemon(); lab.start(); let watcher = lab.watch(&[]);
    let pid = lab.service()["pid"].as_i64().unwrap() as i32; assert!(pid > 1);
    let action_ms = now_ms(); assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    let event = lab.event(watcher, |m| m["kind"] == "service" && m["project"] == "harbor" && m["service"]["status"] == "crashed");
    let recv_ms = event["recv_ms"].as_u64().unwrap();
    assert!(recv_ms >= action_ms && recv_ms - action_ms < 500, "action={action_ms}, recv={recv_ms}");
}
