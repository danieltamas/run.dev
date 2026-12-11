use super::*;

impl Lab {
    pub fn git_at(&self, dir: &Path, args: &[&str]) -> Output {
        self.run_command(self.command_path(Path::new("/usr/bin/git"))
            .args(["-c", "user.name=Acceptance", "-c", "user.email=acceptance@example.invalid",
                "-c", "commit.gpgsign=false", "-c", "protocol.file.allow=always"])
            .arg("-C").arg(dir).args(args))
    }
    pub fn git(&self, args: &[&str]) -> Output { self.git_at(&self.work, args) }
    pub fn deploy_repo(&self, step: &str, timeout: u64) {
        let mut config = self.seed_service();
        self.script(&self.work.join("deploy.sh"), step);
        self.git(&["init", "-b", "main"]).success();
        self.git(&["add", "."]).success(); self.git(&["commit", "-m", "fixture"]).success();
        let remote = self.root.join("remote.git");
        self.git(&["init", "--bare", remote.to_str().unwrap()]).success();
        self.git(&["remote", "add", "origin", remote.to_str().unwrap()]).success();
        self.git(&["push", "-u", "origin", "main"]).success();
        config["services"]["api"]["deploy"] = json!({"branch":"main","env":"none",
            "steps":[{"argv":["./deploy.sh"],"timeout_s":timeout}]});
        self.write_config(&config);
    }
    pub fn blocking_step(&self) -> String {
        format!("#!/bin/sh\necho $$ > '{}'\necho started >> '{}'\nread release < '{}'\n",
            self.root.join("deploy.pid").display(), self.root.join("steps").display(),
            self.root.join("release.fifo").display())
    }
    pub fn fifo(&self) {
        let path = std::ffi::CString::new(self.root.join("release.fifo").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    }
    pub fn prepare(&self) -> Output {
        self.action("deploy_prepare", json!({"project":"harbor","service":"api"}), json!({}), "deploy_prepare:harbor/api")
    }
    pub fn token(&self) -> Value {
        let out = self.prepare(); out.success(); let result = out.json();
        assert_eq!(result["type"], "deploy_prepared");
        assert_eq!(result["service"], "api");
        assert!(!result["token"].as_str().unwrap().is_empty()); result
    }
    pub fn confirm(&self, token: Value) -> Output {
        self.action("deploy_confirm", json!({"project":"harbor","service":"api"}), json!({"token":token}), "deploy:harbor/api")
    }
}
