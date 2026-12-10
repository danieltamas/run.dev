//! One search path for every external tool (`cloak`, `git`, `node`, `npm`, `mkcert`, service commands).
//!
//! A launchd job gets only `PATH=/usr/bin:/bin:/usr/sbin:/sbin` (docs/feasibility.md), so a bare
//! `Command::new("cloak")` fails in the daemon. The order is: inherited `PATH`, `~/.cargo/bin`,
//! `~/.local/bin`, then `RUNDEV_TOOL_DIRS` or the fixed Homebrew and system dirs.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const FIXED_DIRS: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin";

pub fn search_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let fixed = std::env::var("RUNDEV_TOOL_DIRS").unwrap_or_else(|_| FIXED_DIRS.to_string());
    let inherited = std::env::var("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = vec![];
    // Relative entries (`.`, `bin`) and the working directory itself would let the current project's files stand in
    // for trusted tools (security review S12).
    let cwd = std::env::current_dir().ok();
    let mut push = |dir: PathBuf| {
        if dir.is_absolute() && Some(&dir) != cwd.as_ref() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    inherited.split(':').for_each(|d| push(PathBuf::from(d)));
    if let Some(home) = home {
        push(home.join(".cargo/bin"));
        push(home.join(".local/bin"));
    }
    fixed.split(':').for_each(|d| push(PathBuf::from(d)));
    dirs
}

/// The search path as a `PATH` value, for the processes run.dev spawns.
pub fn search_path() -> String {
    search_dirs()
        .iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(":")
}

/// The absolute path of `name`, or `None` when no search dir holds an executable of that name.
/// A name with a `/` is a path already and is returned as it is.
pub fn resolve(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return Some(PathBuf::from(name));
    }
    search_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|p| is_executable(p))
}

/// A `Command` for `name` found on the search path, so a launchd-started daemon finds Homebrew tools. A name not
/// found there never falls back to the inherited PATH (which may hold `.`): it gets a path that cannot exist, so
/// spawning fails like a missing tool (review C7).
pub fn command(name: &str) -> std::process::Command {
    std::process::Command::new(resolve(name).unwrap_or_else(|| Path::new("/dev/null").join(name)))
}

fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Replace the first word of a shell command with its resolved absolute path, quoted.
/// Commands that start with an env assignment, a path or an unknown word are left as they are.
pub fn resolve_command(command: &str) -> String {
    let trimmed = command.trim_start();
    let Some(first) = trimmed.split_whitespace().next() else {
        return command.to_string();
    };
    if first.contains('=') || first.contains('/') {
        return command.to_string();
    }
    match resolve(first) {
        Some(path) => {
            let quoted = shlex::try_quote(&path.to_string_lossy()).map(|q| q.into_owned());
            match quoted {
                Ok(q) => format!("{}{}", q, &trimmed[first.len()..]),
                Err(_) => command.to_string(),
            }
        }
        None => command.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_command_keeps_paths_and_assignments() {
        assert_eq!(resolve_command("/bin/echo hi"), "/bin/echo hi");
        assert_eq!(resolve_command("FOO=1 node x.js"), "FOO=1 node x.js");
    }

    #[test]
    fn resolve_command_leaves_unknown_words() {
        assert_eq!(
            resolve_command("no-such-tool-xyz --flag"),
            "no-such-tool-xyz --flag"
        );
    }
}
