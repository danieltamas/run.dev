#![allow(dead_code)]

pub mod deploy;
pub mod terminal;

use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static SERIAL: AtomicU64 = AtomicU64::new(0);
pub const DEADLINE: Duration = Duration::from_secs(10);

pub fn repo() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")) }
pub fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64 }
pub fn poll(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    loop {
        if condition() { return; }
        assert!(start.elapsed() < DEADLINE, "condition not met within 10 s");
        std::thread::sleep(Duration::from_millis(10));
    }
}
pub fn fixture(name: &str) -> Value {
    serde_json::from_slice(&fs::read(repo().join("protocol/fixtures").join(name)).unwrap()).unwrap()
}
pub fn binary(name: &str) -> PathBuf {
    let (key, default) = match name {
        "rundev" => ("RUNDEV_BIN", "target/debug/rundev"),
        "rundev-probe" => ("RUNDEV_PROBE_BIN", "target/debug/rundev-probe"),
        "RunDev" => ("RUNDEV_APP_BIN", "macos/.build/debug/RunDev"),
        _ => panic!("unknown binary"),
    };
    let path = PathBuf::from(std::env::var_os(key).unwrap_or_else(|| default.into()));
    let path = if path.is_absolute() { path } else { repo().join(path) };
    assert!(path.is_file(), "{name} not built: {}", path.display());
    path
}
pub struct Output { pub status: ExitStatus, pub stdout: String, pub stderr: String }
impl Output {
    pub fn success(&self) { assert!(self.status.success(), "{}\n{}", self.stdout, self.stderr); }
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).expect("stdout must be exactly one JSON value")
    }
}
pub struct Job { child: Child, pub out: PathBuf, pub err: PathBuf, stopped: bool }
impl Job {
    pub fn id(&self) -> u32 { self.child.id() }
    pub fn text(&self) -> String { fs::read_to_string(&self.out).unwrap() }
    pub fn messages(&self) -> Vec<Value> {
        self.text().lines().filter_map(|s| serde_json::from_str(s).ok()).collect()
    }
    pub fn wait(&mut self) -> Output {
        let mut status = None;
        poll(|| { status = self.child.try_wait().unwrap(); status.is_some() });
        Output { status: status.unwrap(), stdout: self.text(), stderr: fs::read_to_string(&self.err).unwrap() }
    }
    pub fn stop(&mut self) {
        if self.stopped { return; }
        self.stopped = true;
        unsafe { libc::kill(-(self.id() as i32), libc::SIGTERM); }
        let until = Instant::now() + Duration::from_millis(150);
        while Instant::now() < until {
            if self.child.try_wait().ok().flatten().is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        unsafe { libc::kill(-(self.id() as i32), libc::SIGKILL); }
        let _ = self.child.wait();
    }
}
impl Drop for Job { fn drop(&mut self) { self.stop(); } }

pub struct Lab {
    pub root: PathBuf,
    pub home: PathBuf,
    pub config: PathBuf,
    pub work: PathBuf,
    pub tools: PathBuf,
    pub action_log: PathBuf,
    jobs: RefCell<Vec<Job>>,
    sequence: Cell<u64>,
    verified: Cell<bool>,
    pub env: RefCell<Vec<(String, String)>>,
}
impl Lab {
    pub fn new() -> Self {
        // Short paths also fit macOS's 104-byte sockaddr_un.sun_path.
        let root = PathBuf::from(format!("/tmp/rd-{}-{}-{}", std::process::id(), now_ms(), SERIAL.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir(&root).unwrap();
        let lab = Self {
            home: root.join("home"), config: root.join("run"), work: root.join("work"),
            tools: root.join("tools"), action_log: root.join("actions.jsonl"), root,
            jobs: RefCell::new(vec![]), sequence: Cell::new(0), verified: Cell::new(false),
            env: RefCell::new(vec![]),
        };
        for path in [&lab.home, &lab.config, &lab.work, &lab.tools] { fs::create_dir(path).unwrap(); }
        fs::create_dir(lab.config.join("projects")).unwrap();
        let out = lab.run_command(lab.command_path(&binary("rundev")).arg("contract"));
        out.success();
        assert_eq!(out.json(), json!({"protocol":{"major":1,"minor":0},"test_contract":1}),
            "unsafe rundev: contract not supported; no other command was sent");
        lab.verified.set(true);
        lab
    }
    pub fn set(&self, key: &str, value: impl ToString) {
        self.env.borrow_mut().push((key.into(), value.to_string()));
    }
    pub fn command_path(&self, path: &Path) -> Command {
        let mut cmd = Command::new(path);
        cmd.env_clear().env("HOME", &self.home).env("RUNDEV_HOME", &self.config)
            .env("PATH", "/usr/bin:/bin").env("RUNDEV_TOOL_DIRS", &self.tools)
            .env("RUNDEV_NO_SYSTEM", "1").env("RUNDEV_HTTP_PORT", "0")
            .env("RUNDEV_HTTPS_PORT", "0").env("RUNDEV_AUTOSTART", "0")
            .env("RUNDEV_TEST_HOOKS", "1").env("RUNDEV_ACTION_LOG", &self.action_log)
            .env("TERM", "xterm-256color").env("LC_ALL", "C").current_dir(&self.work).stdin(Stdio::null());
        for (k,v) in self.env.borrow().iter() { cmd.env(k,v); }
        cmd
    }
    pub fn command(&self, name: &str) -> Command {
        assert!(self.verified.get(), "contract must pass before any other binary command");
        self.command_path(&binary(name))
    }
    pub fn spawn_command(&self, cmd: &mut Command) -> usize {
        let n = self.sequence.get(); self.sequence.set(n+1);
        let out = self.root.join(format!("out-{n}"));
        let err = self.root.join(format!("err-{n}"));
        let child = cmd.process_group(0)
            .stdout(File::create(&out).unwrap()).stderr(File::create(&err).unwrap()).spawn().unwrap();
        let mut jobs = self.jobs.borrow_mut();
        let id = jobs.len(); jobs.push(Job { child, out, err, stopped: false }); id
    }
    pub fn run_command(&self, cmd: &mut Command) -> Output {
        let job = self.spawn_command(cmd);
        self.jobs.borrow_mut()[job].wait()
    }
    pub fn run(&self, name: &str, args: &[&str]) -> Output { self.run_command(self.command(name).args(args)) }
    pub fn stop(&self, id: usize) { self.jobs.borrow_mut()[id].stop(); }
    pub fn pid(&self, id: usize) -> u32 { self.jobs.borrow()[id].id() }
    pub fn text(&self, id: usize) -> String { self.jobs.borrow()[id].text() }
    pub fn messages(&self, id: usize) -> Vec<Value> { self.jobs.borrow()[id].messages() }
    pub fn wait(&self, id: usize) -> Output { self.jobs.borrow_mut()[id].wait() }
    pub fn daemon(&self) -> usize {
        let id = self.spawn_command(self.command("rundev").arg("daemon"));
        poll(|| {
            assert!(self.jobs.borrow_mut()[id].child.try_wait().unwrap().is_none(),
                "daemon exited: {}", fs::read_to_string(&self.jobs.borrow()[id].err).unwrap());
            self.config.join("rundev.sock").exists()
        });
        self.run("rundev-probe", &["hello"]).success(); id
    }
    pub fn request(&self, value: Value) -> Output {
        self.run("rundev-probe", &["request", &value.to_string()])
    }
    pub fn snapshot(&self) -> Value {
        let out = self.request(json!({"type":"get_snapshot"})); out.success(); out.json()
    }
    pub fn action(&self, action: &str, target: Value, args: Value, id: &str) -> Output {
        self.request(json!({"type":"action","action":action,"id":id,"target":target,"args":args}))
    }
    pub fn service_action(&self, action: &str) -> Output {
        self.action(action, json!({"project":"harbor","service":"api"}), json!({}), &format!("{action}:harbor/api"))
    }
    pub fn project(&self) -> Value {
        self.snapshot()["projects"].as_array().unwrap().iter()
            .find(|p| p["name"] == "harbor").expect("harbor missing").clone()
    }
    pub fn service(&self) -> Value {
        self.project()["services"].as_array().unwrap().iter()
            .find(|s| s["name"] == "api").expect("api missing").clone()
    }
    pub fn service_state(&self, state: &str) { poll(|| self.service()["status"] == state); }
    pub fn write_config(&self, value: &Value) {
        fs::write(self.config.join("projects/harbor.yaml"), serde_yaml::to_string(value).unwrap()).unwrap();
    }
    pub fn edit(&self, revision: &str, config: Value) -> Output {
        self.request(json!({"type":"edit","project":"harbor","revision":revision,"config":config}))
    }
    pub fn script(&self, path: &Path, text: &str) {
        if let Some(parent) = path.parent() { fs::create_dir_all(parent).unwrap(); }
        fs::write(path, text).unwrap(); fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    pub fn python(&self) -> PathBuf {
        let out = self.run_command(Command::new("/usr/bin/env").args(["which", "python3"]));
        out.success(); PathBuf::from(out.stdout.trim())
    }
    pub fn seed_service(&self) -> Value {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(![1111,1112].contains(&port));
        let script = self.work.join("serve.py");
        // This fixture is external I/O, not an implementation of any Run.dev behavior.
        self.script(&script, &format!("import http.server, os\nwith open({:?}, 'a') as p: p.write(str(os.getpid()) + '\\n')\nclass Handler(http.server.BaseHTTPRequestHandler):\n def do_GET(self):\n  self.send_response(200); self.end_headers(); self.wfile.write(b'acceptance-service')\nhttp.server.HTTPServer(('127.0.0.1', int(os.environ.get('PORT', '{}'))), Handler).serve_forever()\n",
            self.root.join("service.pid").to_str().unwrap(), port));
        let config = json!({"name":"harbor","domain":"harbor.local","services":{"api":{
            "path":self.work,"command":format!("{} {}", self.python().display(), script.display()),
            "port":port,"subdomain":"api","env":{}}}});
        self.write_config(&config); config
    }
    pub fn start(&self) { self.service_action("start").success(); self.service_state("running"); }
    pub fn reachable(&self) {
        let snapshot = self.snapshot();
        let proxy = &snapshot["proxy"];
        assert_eq!(proxy["state"], "running");
        for (scheme, key) in [("http", "http_port"), ("https", "https_port")] {
            let port = proxy[key].as_u64().unwrap();
            assert!(port > 0 && port <= 65535 && port != 1111 && port != 1112);
            let out = self.run_command(self.command_path(Path::new("/usr/bin/curl")).args([
                "--silent", "--show-error", "--fail", "--insecure", "--noproxy", "*", "--max-time", "2",
                "--resolve", &format!("api.harbor.local:{port}:127.0.0.1"),
                &format!("{scheme}://api.harbor.local:{port}/") ]));
            out.success(); assert_eq!(out.stdout, "acceptance-service");
        }
    }
    pub fn watch(&self, topics: &[&str]) -> usize {
        let mut cmd = self.command("rundev-probe");
        cmd.args(["watch", "--timeout-ms", "9000"]);
        for topic in topics { cmd.args(["--subscribe", topic]); }
        let id = self.spawn_command(&mut cmd);
        poll(|| self.messages(id).iter().any(|m| m["msg"]["type"] == "snapshot")); id
    }
    pub fn event(&self, watcher: usize, predicate: impl Fn(&Value) -> bool) -> Value {
        let mut found = None;
        poll(|| { found = self.messages(watcher).into_iter().find(|m| predicate(&m["msg"])); found.is_some() });
        found.unwrap()
    }
    pub fn stats(&self) -> Value {
        let out = self.request(json!({"type":"get_stats"})); out.success();
        let value = out.json(); assert_eq!(value["type"], "stats"); value
    }
    pub fn cloak(&self, canary: &str) {
        fs::write(self.work.join(".cloak"), "{}").unwrap();
        self.script(&self.tools.join("cloak"), &format!("#!/bin/sh\n[ \"$1\" = export ] || exit 2\nprintf '%s\\n' '{{\"TEST_SECRET\":\"{canary}\"}}'\n"));
    }
    pub fn action_records(&self) -> Vec<Value> {
        fs::read_to_string(&self.action_log).unwrap_or_default().lines()
            .map(|s| serde_json::from_str(s).unwrap()).collect()
    }
    pub fn assert_secret_absent(&self, secret: &str) {
        fn inspect(path: &Path, secret: &[u8]) {
            let metadata = fs::symlink_metadata(path).unwrap();
            if metadata.is_dir() {
                for entry in fs::read_dir(path).unwrap() { inspect(&entry.unwrap().path(), secret); }
            } else if metadata.is_file() {
                assert!(!fs::read(path).unwrap().windows(secret.len()).any(|w| w == secret),
                    "secret in product output {}", path.display());
            }
        }
        assert!(!secret.is_empty());
        inspect(&self.config, secret.as_bytes());
        for job in self.jobs.borrow().iter() {
            inspect(&job.out, secret.as_bytes()); inspect(&job.err, secret.as_bytes());
        }
        if self.action_log.exists() { inspect(&self.action_log, secret.as_bytes()); }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        // Test services and deploy children write only their own PIDs here, never owner PIDs.
        let mut pids = vec![];
        if let Ok(files) = fs::read_dir(&self.root) {
            for entry in files.flatten() {
                if entry.path().extension().is_some_and(|e| e == "pid") {
                    if let Ok(text) = fs::read_to_string(entry.path()) {
                        pids.extend(text.lines().filter_map(|s| s.parse::<i32>().ok()).filter(|p| *p > 1));
                    }
                }
            }
        }
        for pid in &pids { unsafe { libc::kill(-*pid, libc::SIGTERM); libc::kill(*pid, libc::SIGTERM); } }
        for job in self.jobs.get_mut().iter_mut().rev() { job.stop(); }
        for pid in pids { unsafe { libc::kill(-pid, libc::SIGKILL); libc::kill(pid, libc::SIGKILL); } }
        let _ = fs::remove_dir_all(&self.root);
    }
}
