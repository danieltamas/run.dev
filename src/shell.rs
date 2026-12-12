//! `rundev shell <url|project/service>`: a shell in the service directory with the service env.
//! The env is resolved here, in the user's own process (`.env`, YAML, `cloak export`), so a
//! Cloak prompt shows in this terminal and no env value ever crosses the daemon socket. Only the
//! project config (with the literal YAML env the protocol allows) comes from the daemon.

use crate::client::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::unix::process::CommandExt;

/// A URL's folder and the literal YAML env the daemon holds for it; the error is the exit code, already reported.
fn locate(
    target: &str,
    command: &str,
) -> anyhow::Result<Result<(std::path::PathBuf, HashMap<String, String>), i32>> {
    let mut client = Client::connect()?;
    let snapshot = client.request(json!({"type": "get_snapshot"}))?;
    if snapshot["type"] == "error" {
        eprintln!("{}", snapshot["message"].as_str().unwrap_or("refused"));
        return Ok(Err(1));
    }
    let (project, service) = match crate::target::resolve(&snapshot, target) {
        Ok(crate::target::Named::Service { project, service }) => (project, service),
        Ok(crate::target::Named::Project(project)) => {
            eprintln!("{project} is a project; name one of its URLs: rundev {command} <url>");
            return Ok(Err(2));
        }
        Err(message) => {
            eprintln!("{message}");
            return Ok(Err(1));
        }
    };
    let service = service.as_str();
    let config = snapshot["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == project)
        .map(|p| p["config"]["services"][service].clone())
        .filter(Value::is_object);
    let Some(config) = config else {
        eprintln!("no service {target}");
        return Ok(Err(1));
    };
    let Some(dir) = config["path"].as_str().map(std::path::PathBuf::from) else {
        eprintln!("{target} has no path");
        return Ok(Err(1));
    };
    let yaml_env: HashMap<String, String> = config["env"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
        .collect();
    Ok(Ok((dir, yaml_env)))
}

/// `rundev env <url>`: the names a URL's service runs with and where each comes from (`.env`, YAML, Cloak).
/// Values are printed only with `--values`, which the app's Load press uses; like `rundev shell`, they are
/// resolved in this process and never cross the daemon socket.
pub fn env(target: &str, values: bool, json_out: bool) -> anyhow::Result<i32> {
    let (dir, yaml_env) = match locate(target, "env")? {
        Ok(found) => found,
        Err(code) => return Ok(code),
    };
    let (listing, cloak, cloak_error) = crate::core::process::service_env_listing(&dir, &yaml_env);
    let cloak_error = cloak_error.map(|e| e.to_string());
    if json_out {
        let vars: Vec<Value> = listing
            .iter()
            .map(|(name, value, source)| {
                let mut var = json!({"name": name, "source": source});
                if values {
                    var["value"] = json!(value);
                }
                var
            })
            .collect();
        println!(
            "{}",
            json!({"cloak": cloak, "cloak_error": cloak_error, "vars": vars})
        );
        return Ok(0);
    }
    for (name, value, source) in &listing {
        let source = serde_json::to_value(source)
            .ok()
            .and_then(|s| s.as_str().map(String::from))
            .unwrap_or_default();
        if values {
            println!("{name}={value}  ({source})");
        } else {
            println!("{name}  ({source})");
        }
    }
    if let Some(e) = cloak_error {
        eprintln!("rundev env: Cloak values not loaded: {e}");
    }
    Ok(0)
}

pub fn shell(target: &str) -> anyhow::Result<i32> {
    let (dir, yaml_env) = match locate(target, "shell")? {
        Ok(found) => found,
        Err(code) => return Ok(code),
    };

    let (mut vars, _secrets, cloak_error) =
        crate::core::process::resolve_service_env_with_secrets(&dir, &yaml_env);
    if let Some(e) = cloak_error {
        eprintln!("rundev shell: Cloak values not loaded: {e}");
    }
    vars.entry("PATH".to_string())
        .or_insert_with(crate::core::tools::search_path);
    // The shell keeps an inherited PWD that names its cwd; without it, it reports the physical
    // path (/private/tmp/... for /tmp/... on macOS) instead of the configured one. A trailing
    // slash in the YAML path would leave zsh's `%1~` prompt segment empty.
    let pwd = dir.to_string_lossy().trim_end_matches('/').to_string();
    vars.insert(
        "PWD".to_string(),
        if pwd.is_empty() { "/".to_string() } else { pwd },
    );
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string());
    let mut command = std::process::Command::new(&shell);
    command.current_dir(&dir).envs(&vars);
    mark_prompt(&mut command, &shell, target);
    let error = command.exec();
    eprintln!("rundev shell: cannot start {shell}: {error}");
    Ok(1)
}

/// The `run.dev:<service>` prompt tag 0.3 had, so the shell says whose env it holds. The user's
/// own rc files still load first: zsh through a ZDOTDIR whose files source them, bash through
/// --rcfile, any other shell through PS1.
fn mark_prompt(command: &mut std::process::Command, shell: &str, target: &str) {
    let tag = target.replace(['\'', '"', '\\', '$', '`'], "");
    let name = std::path::Path::new(shell)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sh");
    let dir = std::env::temp_dir().join(format!("rundev-shell-{}", tag.replace('/', "-")));
    let written = match name {
        "zsh" => std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join(".zshenv"), "[ -f \"$HOME/.zshenv\" ] && source \"$HOME/.zshenv\"\n"))
            .and_then(|_| {
                let rc = format!(
                    "ZDOTDIR=\"$HOME\"\n[ -f \"$HOME/.zshrc\" ] && source \"$HOME/.zshrc\"\nPROMPT=$'%{{\\e[48;5;31m\\e[97m%}} run.dev:{tag} %{{\\e[0m%}} '\"$PROMPT\"\n"
                );
                std::fs::write(dir.join(".zshrc"), rc)
            })
            .map(|_| {
                command.env("ZDOTDIR", &dir);
            }),
        "bash" => std::fs::create_dir_all(&dir)
            .and_then(|_| {
                let rc = format!(
                    "[ -f \"$HOME/.bashrc\" ] && source \"$HOME/.bashrc\"\nPS1=\"\\[\\e[48;5;31m\\e[97m\\] run.dev:{tag} \\[\\e[0m\\] $PS1\"\n"
                );
                std::fs::write(dir.join("bashrc"), rc)
            })
            .map(|_| {
                command.arg("--rcfile").arg(dir.join("bashrc"));
            }),
        _ => {
            command.env("PS1", format!("run.dev:{tag} $ "));
            Ok(())
        }
    };
    if let Err(e) = written {
        eprintln!("rundev shell: no prompt tag ({e})");
    }
}
