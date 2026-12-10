//! `rundev shell <project>/<service>`: a shell in the service directory with the service env.
//! The env is resolved here, in the user's own process (`.env`, YAML, `cloak export`), so a
//! Cloak prompt shows in this terminal and no env value ever crosses the daemon socket. Only the
//! project config (with the literal YAML env the protocol allows) comes from the daemon.

use crate::client::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::unix::process::CommandExt;

pub fn shell(target: &str) -> anyhow::Result<i32> {
    let Some((project, service)) = target.split_once('/') else {
        eprintln!("usage: rundev shell <project>/<service>");
        return Ok(2);
    };
    let mut client = Client::connect()?;
    let snapshot = client.request(json!({"type": "get_snapshot"}))?;
    if snapshot["type"] == "error" {
        eprintln!("{}", snapshot["message"].as_str().unwrap_or("refused"));
        return Ok(1);
    }
    let config = snapshot["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == project)
        .map(|p| p["config"]["services"][service].clone())
        .filter(Value::is_object);
    let Some(config) = config else {
        eprintln!("no service {target}");
        return Ok(1);
    };
    let Some(dir) = config["path"].as_str().map(std::path::PathBuf::from) else {
        eprintln!("{target} has no path");
        return Ok(1);
    };
    let yaml_env: HashMap<String, String> = config["env"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
        .collect();
    drop(client);

    let (mut vars, _secrets, cloak_error) =
        crate::core::process::resolve_service_env_with_secrets(&dir, &yaml_env);
    if let Some(e) = cloak_error {
        eprintln!("rundev shell: Cloak values not loaded: {e}");
    }
    vars.entry("PATH".to_string())
        .or_insert_with(crate::core::tools::search_path);
    // The shell keeps an inherited PWD that names its cwd; without it, it reports the physical
    // path (/private/tmp/... for /tmp/... on macOS) instead of the configured one.
    vars.insert("PWD".to_string(), dir.to_string_lossy().to_string());
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string());
    let error = std::process::Command::new(&shell)
        .current_dir(&dir)
        .envs(&vars)
        .exec();
    eprintln!("rundev shell: cannot start {shell}: {error}");
    Ok(1)
}
