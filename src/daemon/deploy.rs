//! Two-phase deploy (U5, D10), both phases enforced here, never only in a client:
//! `deploy_prepare` runs the preflight checks and issues a short-lived token bound to the
//! service (one URL, one repo), branch, head commit and commit count; `deploy_confirm` spends the token after
//! re-reading the head. Any check that fails or cannot be read refuses the deploy.

use super::engine::{now_ms, Engine, Reply, State};
use super::projects;
use crate::core::config::{DeployConfig, ProjectConfig};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEFAULT_TOKEN_TTL_MS: u64 = 10_000;
const GIT_READ_LIMIT: Duration = Duration::from_secs(15);

struct Token {
    project: String,
    service: String,
    branch: String,
    head: String,
    commits: u64,
    /// The project file revision at prepare: steps, env policy and repo come from it (review C15).
    revision: String,
    /// The digest of `deploy.sh` at prepare: the script can be git-ignored, so neither the revision nor a clean
    /// tree would see it change.
    script: String,
    /// The repo the deploy runs in, with symlinks resolved, its git directory and origin's push URL: a symlink
    /// switched to another clone or a rewritten remote changes none of the fields above (review 2026-12-11, finding 4).
    repo_id: PathBuf,
    target: GitTarget,
    expires_ms: u64,
}

/// Where git in the repo actually reads and pushes.
#[derive(Clone, PartialEq, Default)]
pub(super) struct GitTarget {
    git_dir: String,
    push_urls: String,
}

/// Variables that point git at another repository or config. They are removed from every git read and every
/// step, so a service `.env` cannot send a validated deploy to another repo (review 2026-12-11, finding 4).
pub(super) const GIT_REDIRECTS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_CONFIG",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
];

pub(super) fn is_git_redirect(name: &str) -> bool {
    GIT_REDIRECTS.contains(&name) || name.starts_with("GIT_CONFIG_KEY_") || name.starts_with("GIT_CONFIG_VALUE_")
}

/// Remove every git redirect the daemon itself inherited from a command's environment.
pub(super) fn strip_git_redirects(command: &mut tokio::process::Command) {
    for name in GIT_REDIRECTS {
        command.env_remove(name);
    }
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(is_git_redirect) {
            command.env_remove(name);
        }
    }
}

/// Read where git in `repo` reads and pushes.
pub(super) async fn git_target(repo: &Path) -> Result<GitTarget, String> {
    Ok(GitTarget {
        git_dir: git(repo, &["rev-parse", "--absolute-git-dir"]).await?,
        // Every push URL: git pushes to all of them, so an added one must change the target too. A repo with no
        // origin has none; removing or adding one later still changes the target.
        push_urls: git(repo, &["remote", "get-url", "--push", "--all", "origin"]).await.unwrap_or_default(),
    })
}

/// Issued tokens and the last or running deploy of each service, keyed `project/service`.
#[derive(Default)]
pub struct DeployState {
    tokens: std::sync::Mutex<HashMap<String, Token>>,
    status: std::sync::Mutex<HashMap<String, Value>>,
    /// Per service: the local day and how many deploys started on it, so "Deploys today" counts deploys,
    /// not services (review C37).
    today: std::sync::Mutex<HashMap<String, (chrono::NaiveDate, u64)>>,
    /// The canonical repo folders with a deploy running. Two URLs can share one folder, and one repo never
    /// runs two deploys at once, whichever URL started them (review 2026-12-11, finding 2).
    repos: std::sync::Mutex<HashSet<PathBuf>>,
}

impl DeployState {
    /// Add each service's `deploy` object to a snapshot project object, for the services that have one.
    pub fn attach(&self, mut project: Value) -> Value {
        let status = self.status.lock().unwrap_or_else(|p| p.into_inner());
        let name = project["name"].as_str().unwrap_or_default().to_string();
        if let Some(services) = project["services"].as_array_mut() {
            for service in services {
                if let Some(deploy) = service["name"].as_str().and_then(|s| status.get(&key(&name, s))) {
                    service["deploy"] = deploy.clone();
                }
            }
        }
        project
    }

    /// Store the service's deploy object with `count_today` added; a deploy that starts counts once.
    pub(super) fn set_status(&self, key: &str, mut deploy: Value) -> Value {
        let day = chrono::Local::now().date_naive();
        let mut today = self.today.lock().unwrap_or_else(|p| p.into_inner());
        let entry = today.entry(key.to_string()).or_insert((day, 0));
        if entry.0 != day {
            *entry = (day, 0);
        }
        if deploy["state"] == "running" {
            entry.1 += 1;
        }
        deploy["count_today"] = json!(entry.1);
        drop(today);
        self.status.lock().unwrap_or_else(|p| p.into_inner()).insert(key.to_string(), deploy.clone());
        deploy
    }

    fn repo_busy(&self, repo: &Path) -> bool {
        self.repos.lock().unwrap_or_else(|p| p.into_inner()).contains(repo)
    }

    /// Reserve the repo for a deploy; false when another deploy holds it.
    fn claim_repo(&self, repo: &Path) -> bool {
        self.repos.lock().unwrap_or_else(|p| p.into_inner()).insert(repo.to_path_buf())
    }

    pub(super) fn release_repo(&self, repo: &Path) {
        self.repos.lock().unwrap_or_else(|p| p.into_inner()).remove(repo);
    }

    fn is_running(&self, key: &str) -> bool {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).get(key).is_some_and(|d| d["state"] == "running")
    }
}

/// What a deploy of one service runs, and where.
pub(super) struct Plan {
    pub config: ProjectConfig,
    /// The service whose repo ships. Each URL is its own repo.
    pub service: String,
    pub deploy: DeployConfig,
    pub repo: PathBuf,
    pub revision: String,
    pub script: String,
    /// The `deploy.sh` bytes whose digest is `script`: a confirmed deploy runs these, not whatever the file holds
    /// by the time its step starts (review 2026-12-11, finding 5).
    pub script_bytes: Option<Vec<u8>>,
    /// `repo` with symlinks resolved: where git and the steps run, and the key of the one-deploy-per-repo reservation.
    pub repo_id: PathBuf,
    /// Set by `deploy_confirm`; each step checks git still reads and pushes there.
    pub target: GitTarget,
}

/// The status, token and log key of one service's deploys.
pub(super) fn key(project: &str, service: &str) -> String {
    format!("{project}/{service}")
}

/// Resolve the service a deploy target names. Without `service`, only a project with exactly one
/// service resolves: picking one of several would ship a repo nobody chose.
fn pick_service(project: &str, config: &ProjectConfig, service: Option<&str>) -> Result<String, String> {
    let mut names: Vec<&String> = config.services.keys().collect();
    names.sort();
    match service {
        Some(name) if config.services.contains_key(name) => Ok(name.to_string()),
        Some(name) => Err(format!("{project} has no service {name}")),
        None if names.len() == 1 => Ok(names[0].clone()),
        None if names.is_empty() => Err(format!("{project} has no service to deploy")),
        None => Err(format!(
            "{project} has {} URLs; name the one to deploy: {}",
            names.len(),
            names.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn plan_for(project: &str, service: Option<&str>) -> Result<Plan, (&'static str, String)> {
    let file = projects::find(project).ok_or(("no_deploy_config", format!("no project {project}")))?;
    let config = file.typed().ok_or(("no_deploy_config", format!("{project}: the project file does not parse")))?;
    let service = pick_service(project, &config, service).map_err(|m| ("no_deploy_config", m))?;
    let svc = &config.services[&service];
    let repo = PathBuf::from(&svc.path);
    let legacy = config.deploy.as_ref().filter(|_| config.services.len() == 1);
    let deploy = match svc.deploy.as_ref().or(legacy) {
        Some(deploy) => deploy.clone(),
        // Checked before `deploy.sh`: the legacy block may carry arguments or steps the default would drop.
        None if config.deploy.is_some() => {
            return Err(("no_deploy_config", format!(
                "{project}: the project-level deploy: block cannot say which of its URLs it ships; move it under services.{service}"
            )))
        }
        None if repo.join("deploy.sh").is_file() => DeployConfig::default_for_deploy_script(),
        None => return Err(("no_deploy_config", format!("{service} has no deploy: key and no ./deploy.sh"))),
    };
    let repo_id = std::fs::canonicalize(&repo).map_err(|e| ("no_deploy_config", format!("{}: {e}", repo.display())))?;
    let script_bytes = std::fs::read(repo_id.join("deploy.sh")).ok();
    let script = script_bytes.as_deref().map(projects::revision).unwrap_or_default();
    let revision = file.revision.clone();
    Ok(Plan { config, service, deploy, repo, revision, script, script_bytes, repo_id, target: GitTarget::default() })
}

/// Run one read-only `git` command in `repo`. Any failure is an `Err` with the reason.
async fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let git = crate::core::tools::resolve("git").ok_or("git is not installed on the tool search path")?;
    let mut command = tokio::process::Command::new(git);
    strip_git_redirects(&mut command);
    let child = command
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
    target: GitTarget,
}

/// The preflight checks, in order. Every failing check is reported, so the user fixes them at once.
async fn preflight(engine: &Engine, project: &str, plan: &Plan) -> Result<Ready, Vec<Value>> {
    let reason = |check: &str, message: String| json!({"check": check, "message": crate::core::text::sanitize(&message)});
    let mut reasons = vec![];
    let branch = &plan.deploy.branch;
    let upstream = format!("origin/{branch}");

    let read = async {
        let dirty = git(&plan.repo_id, &["status", "--porcelain"]).await?;
        let current = git(&plan.repo_id, &["rev-parse", "--abbrev-ref", "HEAD"]).await?;
        let head = git(&plan.repo_id, &["rev-parse", "HEAD"]).await?;
        let behind = count(&git(&plan.repo_id, &["rev-list", "--count", &format!("HEAD..{upstream}")]).await?)?;
        let ahead = count(&git(&plan.repo_id, &["rev-list", "--count", &format!("{upstream}..HEAD")]).await?)?;
        let target = git_target(&plan.repo_id).await?;
        Ok::<_, String>((dirty, current, head, behind, ahead, target))
    };
    let state = match read.await {
        Ok(state) => Some(state),
        Err(message) => {
            reasons.push(reason("git_read", message));
            None
        }
    };
    if let Some((dirty, current, _, behind, _, _)) = &state {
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
    if engine.deploys.is_running(&key(project, &plan.service)) {
        reasons.push(reason("running", format!("a deploy of {} is running", plan.service)));
    } else if engine.deploys.repo_busy(&plan.repo_id) {
        reasons.push(reason("running", format!("a deploy of another URL in {} is running", plan.repo.display())));
    }
    match state {
        Some((_, _, head, _, ahead, target)) if reasons.is_empty() => Ok(Ready { head, commits: ahead, target }),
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
        let plan = match plan_for(project, target["service"].as_str()) {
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
                service: plan.service.clone(),
                branch: plan.deploy.branch.clone(),
                head: ready.head.clone(),
                commits: ready.commits,
                revision: plan.revision.clone(),
                script: plan.script.clone(),
                repo_id: plan.repo_id.clone(),
                target: ready.target.clone(),
                expires_ms,
            },
        );
        Reply::Ok(json!({
            "type": "deploy_prepared", "token": token, "project": project, "service": plan.service, "branch": plan.deploy.branch,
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
        // The target must resolve to the service the token was issued for: a confirm never ships another repo.
        let mut plan = match plan_for(project, target["service"].as_str()) {
            Ok(plan) if plan.service != token.service => {
                return Reply::error("token", format!("the token is for {}, not {}", token.service, plan.service))
            }
            Ok(plan) if plan.revision == token.revision && plan.script == token.script && plan.repo_id == token.repo_id => plan,
            Ok(_) => return Reply::error("token", "the deploy settings changed since deploy_prepare"),
            Err((_, message)) => return Reply::error("token", message),
        };
        // All reads at once: this sits between the click and the first event clients see. The tree must still be
        // clean and on the branch, so a deploy.sh edited after prepare never runs (review C15).
        let range = format!("origin/{}..HEAD", token.branch);
        let (head_args, ahead_args) = (["rev-parse", "HEAD"], ["rev-list", "--count", range.as_str()]);
        let (dirty_args, branch_args) = (["status", "--porcelain"], ["rev-parse", "--abbrev-ref", "HEAD"]);
        let read = async {
            let (head, ahead, dirty, current, git_target) = tokio::join!(
                git(&plan.repo_id, &head_args),
                git(&plan.repo_id, &ahead_args),
                git(&plan.repo_id, &dirty_args),
                git(&plan.repo_id, &branch_args),
                git_target(&plan.repo_id)
            );
            Ok::<_, String>((head?, count(&ahead?)?, dirty?.trim().is_empty(), current? == token.branch, git_target? == token.target))
        };
        match read.await {
            Ok((head, ahead, true, true, true)) if head == token.head && ahead == token.commits => {}
            Ok((_, _, false, _, _)) => return Reply::error("token", "the working tree changed since deploy_prepare"),
            Ok((_, _, _, false, _)) => return Reply::error("token", "the checked-out branch changed since deploy_prepare"),
            Ok((_, _, _, _, false)) => return Reply::error("token", "the git directory or origin's push URL changed since deploy_prepare"),
            Ok(_) => return Reply::error("token", "the head commit changed since deploy_prepare"),
            Err(message) => return Reply::error("token", format!("cannot re-read the head commit: {message}")),
        }
        plan.target = token.target.clone();
        let status_key = key(project, &plan.service);
        if self.deploys.is_running(&status_key) {
            return Reply::error("token", format!("a deploy of {} is already running", plan.service));
        }
        // Held until the deploy ends (`spawn_deploy`); taken under the state lock, like the running check.
        if !self.deploys.claim_repo(&plan.repo_id) {
            return Reply::error("token", format!("a deploy of another URL in {} is running", plan.repo.display()));
        }

        let record = json!({
            "id": id, "action": "deploy_confirm", "target": target, "state": "running",
            "client": client, "started_ms": now_ms(), "existing": false,
        });
        state.running.insert(id.to_string(), record.clone());
        let started = json!({"state": "running", "started_ms": now_ms()});
        let started = self.deploys.set_status(&status_key, started);
        drop(state);
        self.emit("action", json!({"action": record}));
        self.emit("deploy", json!({"project": project, "service": plan.service, "deploy": started}));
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
