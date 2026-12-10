//! The login unit that starts `rundev daemon` at login: a LaunchAgent on macOS, a systemd user
//! unit on Linux. After a reboot the daemon starts with no service running (D9).

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const LABEL: &str = "dev.run.rundev";

/// Write and load the unit for the running `rundev` binary. Returns the unit file path.
pub fn install() -> Result<PathBuf> {
    let binary = std::env::current_exe().context("cannot find the rundev binary")?;
    let home = dirs::home_dir().context("no home directory")?;
    if cfg!(target_os = "macos") {
        install_launch_agent(&home, &binary)
    } else {
        install_systemd_unit(&home, &binary)
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn install_launch_agent(home: &Path, binary: &Path) -> Result<PathBuf> {
    let path = home
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"));
    let log = crate::core::config::config_dir().join("daemon.log");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>EnvironmentVariables</key><dict><key>RUNDEV_LOGIN_UNIT</key><string>1</string></dict>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        xml_escape(&binary.to_string_lossy()),
        xml_escape(&log.to_string_lossy()),
    );
    std::fs::create_dir_all(path.parent().unwrap_or(home))?;
    std::fs::write(&path, plist)?;
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    // bootout fails when the agent is not loaded yet; only bootstrap must succeed.
    let _ = std::process::Command::new("/bin/launchctl")
        .args(["bootout", &domain, &path.to_string_lossy()])
        .status();
    let status = std::process::Command::new("/bin/launchctl")
        .args(["bootstrap", &domain, &path.to_string_lossy()])
        .status()?;
    anyhow::ensure!(
        status.success(),
        "launchctl bootstrap failed for {}",
        path.display()
    );
    Ok(path)
}

fn install_systemd_unit(home: &Path, binary: &Path) -> Result<PathBuf> {
    let path = home.join(".config/systemd/user/rundev.service");
    let unit = format!(
        "[Unit]\nDescription=run.dev daemon\n\n[Service]\nEnvironment=RUNDEV_LOGIN_UNIT=1\nExecStart=\"{}\" daemon\nRestart=on-failure\n\n[Install]\nWantedBy=default.target\n",
        binary.display()
    );
    std::fs::create_dir_all(path.parent().unwrap_or(home))?;
    std::fs::write(&path, unit)?;
    let reload = std::process::Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status()?;
    anyhow::ensure!(reload.success(), "systemctl --user daemon-reload failed");
    let enable = std::process::Command::new("systemctl")
        .args(["--user", "enable", "--now", "rundev.service"])
        .status()?;
    anyhow::ensure!(
        enable.success(),
        "systemctl --user enable rundev.service failed"
    );
    Ok(path)
}
