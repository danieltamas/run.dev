//! Two-phase deploy (U5, D10), both phases enforced here, never only in a client:
//! `deploy_prepare` runs the preflight checks and issues a short-lived token bound to the
//! project, branch, head commit and commit count; `deploy_confirm` spends the token after
//! re-reading the head. Any check that fails or cannot be read refuses the deploy.

use super::engine::{now_ms, Engine, Reply, State};
use super::projects;
use crate::core::config::{DeployConfig, ProjectConfig};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEFAULT_TOKEN_TTL_MS: u64 = 10_000;
const GIT_READ_LIMIT: Duration = Duration::from_secs(15);

struct Token {
    project: String,
    branch: String,
    head: String,
    commits: u64,
    /// The project file revision at prepare: steps, env policy and repo come from it (review C15).
    revision: String,
    /// The digest of `deploy.sh` at prepare: the script can be git-ignored, so neither the revision nor a clean
    /// tree would see it change.
    script: String,
    expires_ms: u64,
}

/// Issued tokens and the last or running deploy of each project.
#[derive(Default)]
pub struct DeployState {
    tokens: std::sync::Mutex<HashMap<String, Token>>,
    status: std::sync::Mutex<HashMap<String, Value>>,
    /// Per project: the local day and how many deploys started on it, so "Deploys today" counts deploys,
    /// not projects (review C37).
    today: std::sync::Mutex<HashMap<String, (chrono::NaiveDate, u64)>>,
}

impl DeployState {
    /// Add the project's `deploy` object to a snapshot project object, when it has one.
    pub fn attach(&self, mut project: Value) -> Value {
        let status = self.status.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(deploy) = project["name"].as_str().and_then(|n| status.get(n)) {
            project["deploy"] = deploy.clone();
        }
        project
    }

    /// Store the project's deploy object with `count_today` added; a deploy that starts counts once.
    pub(super) fn set_status(&self, project: &str, mut deploy: Value) -> Value {
        let day = chrono::Local::now().date_naive();
        let mut today = self.today.lock().unwrap_or_else(|p| p.into_inner());
        let entry = today.entry(project.to_string()).or_insert((day, 0));
        if entry.0 != day {
            *entry = (day, 0);
        }
        if deploy["state"] == "running" {
            entry.1 += 1;
        }
        deploy["count_today"] = json!(entry.1);
        drop(today);
        self.status.lock().unwrap_or_else(|p| p.into_inner()).insert(project.to_string(), deploy.clone());
        deploy
    }

    fn is_running(&self, project: &str) -> bool {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).get(project).is_some_and(|d| d["state"] == "running")
    }
}

/// What a deploy of one project runs, and where.
pub(super) struct Plan {
    pub config: ProjectConfig,
    pub deploy: DeployConfig,
    pub repo: PathBuf,
    pub revision: String,
    pub script: String,
}

/// The repo is the directory of the project's first service (by name): where `./deploy.sh` lives.
fn plan_for(project: &str) -> Result<Plan, (&'static str, String)> {
    let file = projects::find(project).ok_or(("no_deploy_config", format!("no project {project}")))?;
    let config = file.typed().ok_or(("no_deploy_config", format!("{project}: the project file does not parse")))?;
    let mut names: Vec<&String> = config.services.keys().collect();
    names.sort();
    let repo = names
        .first()
        .map(|n| PathBuf::from(&config.services[*n].path))
        .ok_or(("no_deploy_config", format!("{project} has no service directory to deploy from")))?;
    let deploy = match &config.deploy {
        Some(deploy) => deploy.clone(),
        None if repo.join("deploy.sh").is_file() => DeployConfig::default_for_deploy_script(),
        None => return Err(("no_deploy_config", format!("{project} has no deploy: key and no ./deploy.sh"))),
    };
    let script = std::fs::read(repo.join("deploy.sh")).map(|bytes| projects::revision(&bytes)).unwrap_or_default();
    Ok(Plan { config, deploy, repo, revision: file.revision.clone(), script })
}

/// Run one read-only `git` command in `repo`. Any failure is an `Err` with the reason.
async fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let git = crate::core::tools::resolve("git").ok_or("git is not installed on the tool search path")?;
    let child = tokio::process::Command::new(git)
        .args(args)
        .current_dir(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(GIT_READ_LIMIT, child)
        .await
        .map_err(|_| format!("git {} timed out", args.join(" ")))?
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.lines().next().unwrap_or("failed").trim().to_string();
        return Err(format!("git {}: {first}", args.join(" ")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn count(text: &str) -> Result<u64, String> {
    text.trim().parse().map_err(|_| format!("unreadable commit count {text:?}"))
}

/// The head commit and the commits ahead of the remote, after every preflight check passed.
struct Ready {
    head: String,
    commits: u64,
}

/// The preflight checks, in order. Every failing check is reported, so the user fixes them at once.
async fn preflight(engine: &Engine, project: &str, plan: &Plan) -> Result<Ready, Vec<Value>> {
    let reason = |check: &str, message: String| json!({"check": check, "message": crate::core::text::sanitize(&message)});
    let mut reasons = vec![];
    let branch = &plan.deploy.branch;
    let upstream = format!("origin/{branch}");

    let read = async {
        let dirty = git(&plan.repo, &["status", "--porcelain"]).await?;
        let current = git(&plan.repo, &["rev-parse", "--abbrev-ref", "HEAD"]).await?;
        let head = git(&plan.repo, &["rev-parse", "HEAD"]).await?;
        let behind = count(&git(&plan.repo, &["rev-list", "--count", &format!("HEAD..{upstream}")]).await?)?;
        let ahead = count(&git(&plan.repo, &["rev-list", "--count", &format!("{upstream}..HEAD")]).await?)?;
        Ok::<_, String>((dirty, current, head, behind, ahead))
    };
    let state = match read.await {
        Ok(state) => Some(state),
        Err(message) => {
            reasons.push(reason("git_read", message));
            None
        }
    };
    if let Some((dirty, current, _, behind, _)) = &state {
        let changed = dirty.lines().filter(|l| !l.trim().is_empty()).count();
        if changed > 0 {
            reasons.push(reason("clean_tree", format!("{changed} {} uncommitted changes", if changed == 1 { "file has" } else { "files have" })));
        }
        if current != branch {
            reasons.push(reason("branch", format!("the current branch is {current}, not {branch}")));
        }
        if *behind > 0 {
            reasons.push(reason("behind", format!("{branch} is {behind} commit{} behind {upstream}", if *behind == 1 { "" } else { "s" })));
        }
    }
    if engine.deploys.is_running(project) {
        reasons.push(reason("running", format!("a deploy of {project} is running")));
    }
    match state {
        Some((_, _, head, _, ahead)) if reasons.is_empty() => Ok(Ready { head, commits: ahead }),
        _ => Err(reasons),
    }
}

fn new_token() -> String {
    let mut bytes = [0u8; 8];
    // ring's system RNG only fails when the OS has no entropy source; a fixed token is never used.
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).expect("system random source");
    format!("dpt_{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn token_ttl_ms() -> u64 {
    std::env::var("RUNDEV_DEPLOY_TOKEN_TTL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_TOKEN_TTL_MS)
}

impl Engine {
    pub(super) async fn deploy_prepare(&self, target: &Value) -> Reply {
        let Some(project) = target["project"].as_str() else {
            return Reply::error("invalid", "deploy_prepare needs a project");
        };
        let plan = match plan_for(project) {
            Ok(plan) => plan,
            Err((check, message)) => return preflight_error(vec![json!({"check": check, "message": message})]),
        };
        let ready = match preflight(self, project, &plan).await {
            Ok(ready) => ready,
            Err(reasons) => return preflight_error(reasons),
        };
        let token = new_token();
        let expires_ms = now_ms() + token_ttl_ms();
        let steps: Vec<Value> = plan.deploy.steps.iter().map(|s| json!({"argv": s.argv, "timeout_s": s.timeout_s})).collect();
        let mut tokens = self.deploys.tokens.lock().unwrap_or_else(|p| p.into_inner());
        let now = now_ms();
        tokens.retain(|_, t| t.expires_ms > now);
        tokens.insert(
            token.clone(),
            Token {
                project: project.to_string(),
                branch: plan.deploy.branch.clone(),
                head: ready.head.clone(),
                commits: ready.commits,
                revision: plan.revision.clone(),
                script: plan.script.clone(),
                expires_ms,
            },
        );
        Reply::Ok(json!({
            "type": "deploy_prepared", "token": token, "project": project, "branch": plan.deploy.branch,
            "head": ready.head, "commits": ready.commits, "steps": steps, "expires_ms": expires_ms,
        }))
    }

    /// Spend the token and start the deploy. Called with the state lock held (see `Engine::action`).
    pub(super) async fn deploy_confirm(
        &self,
        mut state: tokio::sync::MutexGuard<'_, State>,
        client: &str,
        id: &str,
        target: &Value,
        args: &Value,
    ) -> Reply {
        let Some(project) = target["project"].as_str() else {
            return Reply::error("invalid", "deploy_confirm needs a project");
        };
        let Some(token_text) = args["token"].as_str() else {
            return Reply::error("token", "deploy_confirm needs the token from deploy_prepare");
        };
        // The token is removed before any check: a token is spent by its first use, valid or not.
        let token = self.deploys.tokens.lock().unwrap_or_else(|p| p.into_inner()).remove(token_text);
        let Some(token) = token else { return Reply::error("token", "unknown or already used deploy token") };
        if token.project != project {
            return Reply::error("token", format!("the token is for {}, not {project}", token.project));
        }
        if now_ms() > token.expires_ms {
            return Reply::error("token", "the deploy token expired");
        }
        let plan = match plan_for(project) {
            Ok(plan) if plan.revision == token.revision && plan.script == token.script => plan,
            Ok(_) => return Reply::error("token", "the deploy settings changed since deploy_prepare"),
            Err((_, message)) => return Reply::error("token", message),
        };
        // All reads at once: this sits between the click and the first event clients see. The tree must still be
        // clean and on the branch, so a deploy.sh edited after prepare never runs (review C15).
        let range = format!("origin/{}..HEAD", token.branch);
        let (head_args, ahead_args) = (["rev-parse", "HEAD"], ["rev-list", "--count", range.as_str()]);
        let (dirty_args, branch_args) = (["status", "--porcelain"], ["rev-parse", "--abbrev-ref", "HEAD"]);
        let read = async {
            let (head, ahead, dirty, current) = tokio::join!(
                git(&plan.repo, &head_args),
                git(&plan.repo, &ahead_args),
                git(&plan.repo, &dirty_args),
                git(&plan.repo, &branch_args)
            );
            Ok::<_, String>((head?, count(&ahead?)?, dirty?.trim().is_empty(), current? == token.branch))
        };
        match read.await {
            Ok((head, ahead, true, true)) if head == token.head && ahead == token.commits => {}
            Ok((_, _, false, _)) => return Reply::error("token", "the working tree changed since deploy_prepare"),
            Ok((_, _, _, false)) => return Reply::error("token", "the checked-out branch changed since deploy_prepare"),
            Ok(_) => return Reply::error("token", "the head commit changed since deploy_prepare"),
            Err(message) => return Reply::error("token", format!("cannot re-read the head commit: {message}")),
        }
        if self.deploys.is_running(project) {
            return Reply::error("token", format!("a deploy of {project} is already running"));
        }

        let record = json!({
            "id": id, "action": "deploy_confirm", "target": target, "state": "running",
            "client": client, "started_ms": now_ms(), "existing": false,
        });
        state.running.insert(id.to_string(), record.clone());
        let started = json!({"state": "running", "started_ms": now_ms()});
        let started = self.deploys.set_status(project, started);
        drop(state);
        self.emit("action", json!({"action": record}));
        self.emit("deploy", json!({"project": project, "deploy": started}));
        if let Some(engine) = self.this.upgrade() {
            engine.spawn_deploy(project.to_string(), id.to_string(), record.clone(), plan);
        }
        Reply::Ok(json!({"type": "action_record", "action": record}))
    }
}

fn preflight_error(reasons: Vec<Value>) -> Reply {
    let mut extra = Map::new();
    extra.insert("reasons".into(), Value::Array(reasons));
    Reply::Error { code: "preflight", message: "deploy refused".to_string(), extra }
}
