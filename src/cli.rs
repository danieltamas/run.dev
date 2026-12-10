//! CLI commands. Each one goes through the daemon; with `--json` it prints exactly one protocol
//! value on stdout (`snapshot`, `action_record`, `logs` or `error`). Exit codes: 0 success,
//! 1 the daemon refused or failed, 3 the daemon is unreachable or too old.

use crate::client::{Client, Unreachable};
use serde_json::{json, Value};
use std::io::{BufRead, IsTerminal, Write};

/// The CLI exit code for an error: 3 when the daemon is unreachable or too old, else 1.
pub fn exit_code(error: &anyhow::Error) -> i32 {
    if error.downcast_ref::<Unreachable>().is_some() {
        3
    } else {
        1
    }
}

/// Run a command body; an unreachable daemon becomes exit 3 with the reason on stderr.
pub fn run(body: impl FnOnce() -> anyhow::Result<i32>) -> i32 {
    body().unwrap_or_else(|e| {
        eprintln!("{e}");
        exit_code(&e)
    })
}

/// Print a reply: the JSON itself with `--json`, else `human` for success or the message for an
/// error. Returns the exit code.
fn finish(reply: &Value, json: bool, human: impl FnOnce(&Value)) -> i32 {
    let failed = reply["type"] == "error" || reply["action"]["state"] == "failed";
    if json {
        println!("{reply}");
    } else if reply["type"] == "error" {
        eprintln!("{}", reply["message"].as_str().unwrap_or("refused"));
        for reason in reply["reasons"].as_array().into_iter().flatten() {
            eprintln!(
                "  {}: {}",
                reason["check"].as_str().unwrap_or("?"),
                reason["message"].as_str().unwrap_or("")
            );
        }
    } else if failed {
        eprintln!("{}", reply["action"]["reason"].as_str().unwrap_or("failed"));
    } else {
        human(reply);
    }
    i32::from(failed)
}

fn action(client: &mut Client, action: &str, id: String, target: Value) -> anyhow::Result<Value> {
    client.request(json!({"type": "action", "action": action, "id": id, "target": target}))
}

fn snapshot(client: &mut Client) -> anyhow::Result<Value> {
    client.request(json!({"type": "get_snapshot"}))
}

/// `rundev up [project]`: start one project, or every project. One action either way, so `--json` prints
/// exactly one `action_record` (review C26), also when there are no projects.
pub fn up(project: Option<&str>, json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = match project {
        Some(name) => action(
            &mut client,
            "start_project",
            format!("start_project:{name}"),
            json!({"project": name}),
        )?,
        None => action(&mut client, "start_all", "start_all".to_string(), json!({}))?,
    };
    Ok(finish(&reply, json, |_| {
        println!("Started {}", project.unwrap_or("every project"))
    }))
}

/// `rundev preview <project> <branch> <path>`: run a worktree of the project next to it at
/// `<branch>.<project domain>`, on free ports. `--json` prints the `action_record`; its `result` has the domain.
pub fn preview(
    project: &str,
    branch: &str,
    path: &std::path::Path,
    json: bool,
) -> anyhow::Result<i32> {
    let path = std::path::absolute(path)?;
    let mut client = Client::connect()?;
    let reply = client.request(json!({
        "type": "action", "action": "preview", "id": format!("preview:{project}:{branch}"),
        "target": {"project": project}, "args": {"branch": branch, "path": path},
    }))?;
    Ok(finish(&reply, json, |r| {
        println!(
            "Preview of {project} at https://{}",
            r["action"]["result"]["domain"].as_str().unwrap_or("?")
        )
    }))
}

/// `rundev preview-stop <project> <branch>`.
pub fn preview_stop(project: &str, branch: &str, json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = client.request(json!({
        "type": "action", "action": "preview_stop", "id": format!("preview_stop:{project}:{branch}"),
        "target": {"project": project}, "args": {"branch": branch},
    }))?;
    Ok(finish(&reply, json, |_| {
        println!("Stopped the {branch} preview of {project}")
    }))
}

/// `rundev down [project]`: stop one project, or everything.
pub fn down(project: Option<&str>, json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = match project {
        Some(name) => action(
            &mut client,
            "stop_project",
            format!("stop_project:{name}"),
            json!({"project": name}),
        )?,
        None => action(&mut client, "stop_all", "stop_all".to_string(), json!({}))?,
    };
    Ok(finish(&reply, json, |_| {
        println!("Stopped {}", project.unwrap_or("every service"))
    }))
}

/// `rundev logs <project>/<service>` or `rundev logs deploy:<project>`: the last lines.
pub fn logs(target: &str, json: bool) -> anyhow::Result<i32> {
    let source = if target.contains(':') {
        target.to_string()
    } else {
        format!("service:{target}")
    };
    let mut client = Client::connect()?;
    let reply = client.request(json!({"type": "get_logs", "source": source, "tail": 200}))?;
    Ok(finish(&reply, json, |logs| {
        for line in logs["lines"].as_array().into_iter().flatten() {
            println!("{}", line["text"].as_str().unwrap_or_default());
        }
    }))
}

/// `rundev status`: every service with its state.
pub fn status(json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = snapshot(&mut client)?;
    Ok(finish(&reply, json, |snapshot| {
        let proxy = &snapshot["proxy"];
        println!(
            "proxy {} (http {}, https {})",
            proxy["state"].as_str().unwrap_or("?"),
            proxy["http_port"],
            proxy["https_port"]
        );
        for project in snapshot["projects"].as_array().into_iter().flatten() {
            println!(
                "{}  ({})",
                shown(&project["name"]),
                shown(&project["domain"])
            );
            for s in project["services"].as_array().into_iter().flatten() {
                println!(
                    "  {:<12} {:<10} {}",
                    shown(&s["name"]),
                    shown(&s["status"]),
                    shown(&s["domain"])
                );
            }
        }
    }))
}

/// `rundev list`: every project and its domains.
pub fn list(json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = snapshot(&mut client)?;
    Ok(finish(&reply, json, |snapshot| {
        let projects = snapshot["projects"].as_array().cloned().unwrap_or_default();
        if projects.is_empty() {
            println!("No projects. Open `rundev` and press [a] to create one.");
        }
        for project in projects {
            let services = project["services"].as_array().cloned().unwrap_or_default();
            println!(
                "  {}  ({})  {} service(s)",
                shown(&project["name"]),
                shown(&project["domain"]),
                services.len()
            );
            for s in services {
                println!(
                    "    {}  {}  localhost:{}",
                    shown(&s["name"]),
                    shown(&s["domain"]),
                    s["port"]
                );
            }
        }
    }))
}

/// `rundev remove <project>`: stop its services and delete its project file.
pub fn remove(project: &str, json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = action(
        &mut client,
        "remove_project",
        format!("remove_project:{project}"),
        json!({"project": project}),
    )?;
    Ok(finish(&reply, json, |_| {
        println!("Removed project '{project}'")
    }))
}

/// `rundev clean`: stop every service, remove the hosts block and the saved state.
pub fn clean(json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = action(&mut client, "clean", "clean".to_string(), json!({}))?;
    Ok(finish(&reply, json, |_| {
        println!("Stopped every service, cleaned /etc/hosts and the saved state.")
    }))
}

/// `rundev doctor` and `rundev setup` first ask the daemon for its `setup_check`. Returns the
/// exit code; 0 lets the caller go on with the local checks or install steps.
/// The daemon's `setup_check`, before `doctor` and `setup` do their local work. Prints only a refusal (the
/// command then ends); on success the local command prints its own report.
pub fn setup_check(json: bool) -> anyhow::Result<i32> {
    let mut client = Client::connect()?;
    let reply = action(
        &mut client,
        "setup_check",
        "setup_check".to_string(),
        json!({}),
    )?;
    if reply["type"] == "error" || reply["action"]["state"] == "failed" {
        return Ok(finish(&reply, json, |_| {}));
    }
    Ok(0)
}

/// The `setup_check` `action_record`, for the JSON output of `doctor` and `setup`.
pub fn setup_report() -> anyhow::Result<Value> {
    let mut client = Client::connect()?;
    action(&mut client, "setup_check", "setup_check".to_string(), json!({}))
}

/// `rundev deploy <project>`: prepare, show the summary, and confirm only after an interactive
/// "y" (D10). Without a terminal there is no one to confirm, so nothing is prepared.
pub fn deploy(project: &str, json: bool) -> anyhow::Result<i32> {
    if !std::io::stdin().is_terminal() {
        eprintln!("rundev deploy needs a terminal to confirm");
        return Ok(1);
    }
    let mut client = Client::connect()?;
    let prepared = action(
        &mut client,
        "deploy_prepare",
        format!("deploy_prepare:{project}"),
        json!({"project": project}),
    )?;
    if prepared["type"] == "error" {
        return Ok(finish(&prepared, json, |_| {}));
    }
    let head = prepared["head"].as_str().unwrap_or_default();
    // The summary goes to stderr so stdout stays one JSON value with --json.
    eprintln!(
        "Deploy {project}: branch {}, head {}, {} commit(s) ahead of origin",
        prepared["branch"].as_str().unwrap_or("?"),
        &head[..head.len().min(12)],
        prepared["commits"]
    );
    for step in prepared["steps"].as_array().into_iter().flatten() {
        let argv: Vec<&str> = step["argv"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        eprintln!("  {}  (timeout {} s)", argv.join(" "), step["timeout_s"]);
    }
    eprint!("Deploy now? [y/N] ");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    if answer.trim() != "y" {
        eprintln!("Not deployed.");
        return Ok(1);
    }
    let confirmed = client.request(
        json!({"type": "action", "action": "deploy_confirm", "id": format!("deploy:{project}"),
        "target": {"project": project}, "args": {"token": prepared["token"]}}),
    )?;
    Ok(finish(&confirmed, json, |_| {
        println!("Deploy started. Follow it with `rundev logs deploy:{project}`.")
    }))
}

/// A name or domain from the daemon, made safe for a terminal: a hand-edited project file can hold escape codes
/// that the daemon's own edit check never saw (review S13).
fn shown(value: &Value) -> String {
    crate::core::text::sanitize(value.as_str().unwrap_or(""))
}
