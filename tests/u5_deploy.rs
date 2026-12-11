mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

// Acceptance: A dirty tree, a wrong branch, a branch behind its remote, or a failed `git` read each block the
// deploy with a reason, and no step runs.
#[test]
fn dirty_wrong_branch_behind_and_git_read_failure_block_deploy() {
    for check in ["clean_tree", "branch", "behind", "git_read"] {
        let lab = Lab::new(); lab.deploy_repo(&lab.blocking_step(), 9); lab.fifo();
        match check {
            "clean_tree" => fs::write(lab.work.join("dirty"), "untracked").unwrap(),
            "branch" => lab.git(&["checkout", "-b", "other"]).success(),
            "behind" => {
                let clone = lab.root.join("other");
                lab.git(&["clone", "--branch", "main", lab.root.join("remote.git").to_str().unwrap(), clone.to_str().unwrap()]).success();
                lab.git_at(&clone, &["commit", "--allow-empty", "-m", "remote ahead"]).success();
                lab.git_at(&clone, &["push", "origin", "main"]).success(); lab.git(&["fetch", "origin"]).success();
            }
            "git_read" => fs::rename(lab.work.join(".git"), lab.root.join("hidden-git")).unwrap(),
            _ => unreachable!(),
        }
        lab.daemon(); let out = lab.prepare(); assert_eq!(out.status.code(), Some(1));
        let error = out.json(); assert_eq!(error["code"], "preflight");
        assert!(error["reasons"].as_array().unwrap().iter().any(|r| r["check"] == check && !r["message"].as_str().unwrap().is_empty()));
        assert!(!lab.root.join("steps").exists(), "a refused deploy executed a step");
    }
}

// Acceptance: A project with two deployable services refuses a deploy without a service and runs no step.
#[test]
fn multiple_services_without_target_service_refuses_deploy_and_runs_no_step() {
    let lab = Lab::new(); lab.fifo(); lab.deploy_repo(&lab.blocking_step(), 9);
    let mut config: Value = serde_yaml::from_slice(&fs::read(lab.config.join("projects/harbor.yaml")).unwrap()).unwrap();
    let web = lab.root.join("web");
    lab.git(&["clone", "--branch", "main", lab.root.join("remote.git").to_str().unwrap(), web.to_str().unwrap()]).success();
    config["services"]["web"] = config["services"]["api"].clone();
    config["services"]["web"]["path"] = json!(web);
    config["services"]["web"]["subdomain"] = json!("web");
    lab.write_config(&config); lab.daemon();
    let out = lab.action("deploy_prepare", json!({"project":"harbor"}), json!({}), "deploy_prepare:harbor");
    assert_eq!(out.status.code(), Some(1));
    let error = out.json(); assert_eq!(error["code"], "preflight");
    assert!(error["reasons"].as_array().unwrap().iter().any(|r| r["check"] == "no_deploy_config" && !r["message"].as_str().unwrap().is_empty()));
    assert!(!lab.root.join("steps").exists(), "a refused deploy executed a step");
}

// Acceptance: `deploy_confirm` without a valid token, with an expired token, or after a new commit starts nothing.
#[test]
fn invalid_expired_or_changed_head_token_starts_nothing() {
    for case in ["missing", "unknown", "expired", "changed_head", "used"] {
        let lab = Lab::new(); lab.fifo(); lab.deploy_repo(&lab.blocking_step(), 9);
        if case == "expired" { lab.set("RUNDEV_DEPLOY_TOKEN_TTL_MS", 25); }
        lab.daemon();
        let prepared = lab.token(); let mut args = json!({"token":prepared["token"]});
        match case {
            "missing" => args = json!({}),
            "unknown" => args = json!({"token":"unknown-token"}),
            "expired" => poll(|| now_ms() > prepared["expires_ms"].as_u64().unwrap()),
            "changed_head" => lab.git(&["commit", "--allow-empty", "-m", "new head"]).success(),
            "used" => {
                // Finish the first authorized deploy before retrying its consumed token.
                lab.confirm(prepared["token"].clone()).success();
                poll(|| lab.root.join("steps").exists());
                lab.run_command(lab.command_path(std::path::Path::new("/bin/sh")).args([
                    "-c", "printf 'release\\n' > \"$1\"", "sh", lab.root.join("release.fifo").to_str().unwrap()])).success();
                poll(|| lab.service()["deploy"]["state"] == "succeeded");
            }
            _ => unreachable!(),
        }
        let before = fs::read(lab.root.join("steps")).unwrap_or_default();
        let out = lab.action("deploy_confirm", json!({"project":"harbor","service":"api"}), args, "deploy:harbor/api");
        assert_eq!(out.status.code(), Some(1)); assert_eq!(out.json()["code"], "token");
        assert_eq!(fs::read(lab.root.join("steps")).unwrap_or_default(), before);
        assert_ne!(lab.service()["deploy"]["state"], "running");
    }
}

// Acceptance: A step that exceeds its timeout fails the deploy and leaves no child process.
#[test]
fn timed_out_step_fails_deploy_and_leaves_no_children() {
    let lab = Lab::new(); lab.fifo();
    let script = format!("#!/bin/sh\necho $$ > '{}'\ntrap 'exit 0' TERM\n/bin/sh -c 'echo $$ > \"$1\"; read x < \"$2\"' sh '{}' '{}' &\nwait\n",
        lab.root.join("deploy.pid").display(), lab.root.join("child.pid").display(), lab.root.join("release.fifo").display());
    // clock-wait: timeout_s is the only deploy-timeout seam; a 1 s step is required.
    lab.deploy_repo(&script, 1); lab.daemon(); let watcher = lab.watch(&[]);
    lab.confirm(lab.token()["token"].clone()).success();
    poll(|| lab.root.join("child.pid").exists());
    let event = lab.event(watcher, |m| m["kind"] == "deploy" && m["project"] == "harbor" && m["service"] == "api" && m["deploy"]["state"] == "failed");
    assert!(!event["msg"]["deploy"]["reason"].as_str().unwrap().is_empty());
    for file in ["deploy.pid", "child.pid"] {
        let pid: i32 = fs::read_to_string(lab.root.join(file)).unwrap().trim().parse().unwrap();
        poll(|| unsafe { libc::kill(pid, 0) == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) });
    }
}

// Acceptance: `rundev deploy` with stdin not a TTY exits non-zero and runs no step.
#[test]
fn deploy_without_tty_exits_nonzero_and_runs_no_step() {
    let lab = Lab::new(); lab.fifo(); lab.deploy_repo(&lab.blocking_step(), 9); lab.daemon();
    let out = lab.run("rundev", &["deploy", "harbor"]);
    assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.contains("rundev deploy needs a terminal to confirm"));
    assert!(!lab.root.join("steps").exists());
}

// Acceptance: A deploy started by one `rundev-probe` client shows as running in a second one.
#[test]
fn deploy_from_one_probe_is_running_in_second_probe() {
    let lab = Lab::new(); lab.fifo(); lab.deploy_repo(&lab.blocking_step(), 9); lab.daemon();
    let second = lab.watch(&[]); let token: Value = lab.token()["token"].clone();
    lab.confirm(token).success();
    let event = lab.event(second, |m| m["kind"] == "deploy" && m["project"] == "harbor" && m["service"] == "api" && m["deploy"]["state"] == "running");
    assert!(event["recv_ms"].as_u64().is_some());
    assert_eq!(lab.service()["deploy"]["state"], "running");
}
