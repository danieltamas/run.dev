//! Project files as the daemon sees them: read from disk on each use, so a hand edit is
//! visible at once, and written only through a staged file and a rename.

use crate::core::config::{projects_dir, ProjectConfig};
use serde_json::Value;
use std::path::PathBuf;

pub struct ProjectFile {
    pub name: String,
    pub path: PathBuf,
    pub revision: String,
    /// The YAML file as data, every key kept.
    pub config: Value,
}

impl ProjectFile {
    pub fn typed(&self) -> Option<ProjectConfig> {
        let mut typed: ProjectConfig = serde_json::from_value(self.config.clone()).ok()?;
        typed.config_path = self.path.clone();
        Some(typed)
    }
}

/// `sha256:` and the first 16 hex digits of the SHA-256 of the file bytes.
pub fn revision(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let hex: String = digest
        .as_ref()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:{hex}")
}

fn read_file(path: PathBuf) -> Option<ProjectFile> {
    let bytes = std::fs::read(&path).ok()?;
    let config: Value = serde_yaml::from_slice(&bytes).ok()?;
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let name = config
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or(stem);
    Some(ProjectFile {
        name,
        revision: revision(&bytes),
        config,
        path,
    })
}

/// Every readable project file, sorted by name.
pub fn all() -> Vec<ProjectFile> {
    let Ok(entries) = std::fs::read_dir(projects_dir()) else {
        return vec![];
    };
    let mut files: Vec<ProjectFile> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .filter_map(read_file)
        // A hand-written file can hold any text; names with control or invisible characters never reach a snapshot,
        // a terminal or the app (security review S13).
        // No `/` either: `project/service` is the deploy, log and row key, and a slash in a name would let two
        // services share one (review 2026-12-11, finding 6).
        .filter(|f| {
            is_key_part(&f.name)
                && f.config["services"]
                    .as_object()
                    .is_none_or(|m| m.keys().all(|k| is_key_part(k)))
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

pub fn find(name: &str) -> Option<ProjectFile> {
    all().into_iter().find(|p| p.name == name)
}

pub enum EditError {
    Stale(String),
    NotFound(String),
    Invalid(String),
    Io(String),
}

/// Write `config` as project `project` if the file on disk still has `expected_revision`
/// (`"new"` for a project that must not exist yet). Returns the new revision.
pub fn write(project: &str, expected_revision: &str, config: &Value) -> Result<String, EditError> {
    let typed: ProjectConfig = serde_json::from_value(config.clone())
        .map_err(|e| EditError::Invalid(format!("config: {e}")))?;
    if !is_safe_name(&typed.name) {
        return Err(EditError::Invalid(format!(
            "project name {:?} is not a valid file name",
            typed.name
        )));
    }
    if let Some(bad) = typed.services.keys().find(|key| !is_key_part(key)) {
        return Err(EditError::Invalid(format!(
            "service name {bad:?} has a slash, control or invisible characters"
        )));
    }
    // Every client saves through here, so the service rules live here (QA F-05): project files sit in the
    // config dir, where a relative path has no meaning, and a service with no command cannot start.
    for (name, service) in &typed.services {
        if service.command.trim().is_empty() {
            return Err(EditError::Invalid(format!(
                "service {name} needs a command"
            )));
        }
        if !std::path::Path::new(&service.path).is_absolute() {
            return Err(EditError::Invalid(format!(
                "service {name} needs an absolute folder path, not {:?}",
                service.path
            )));
        }
    }
    let existing = find(project);
    let path = match (&existing, expected_revision) {
        (Some(_), "new") => return Err(EditError::Stale(format!("{project} already exists"))),
        (Some(file), rev) if file.revision != rev => {
            return Err(EditError::Stale(format!(
                "{project} changed since revision {rev}"
            )))
        }
        // A rename moves the file to the new name, so the old name is free for a new project.
        (Some(file), _) if file.name != typed.name => {
            projects_dir().join(format!("{}.yaml", typed.name))
        }
        (Some(file), _) => file.path.clone(),
        (None, "new") => projects_dir().join(format!("{}.yaml", typed.name)),
        (None, _) => return Err(EditError::NotFound(format!("no project {project}"))),
    };
    let renamed_from = existing
        .as_ref()
        .map(|f| f.path.clone())
        .filter(|old| *old != path);
    // A new or renamed project never replaces a file already at its path, even one that does not parse (review
    // C4/S9): `find` skips unreadable files, so absence there is not absence on disk.
    let moves_to_new_path = existing.as_ref().map_or(true, |f| f.path != path);
    if moves_to_new_path && (path.exists() || find(&typed.name).is_some()) {
        return Err(EditError::Stale(format!(
            "a project named {} already exists",
            typed.name
        )));
    }
    let yaml = serde_yaml::to_string(config).map_err(|e| EditError::Invalid(e.to_string()))?;
    let dir = path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(projects_dir);
    std::fs::create_dir_all(&dir).map_err(|e| EditError::Io(e.to_string()))?;
    let staged = dir.join(format!(".{}.yaml.{}.tmp", typed.name, std::process::id()));
    std::fs::write(&staged, yaml.as_bytes()).map_err(|e| EditError::Io(e.to_string()))?;
    // A new path is claimed with a hard link, which fails when a file appeared there since the check above (a hand
    // edit, another tool): creation never replaces (review C4). An in-place edit replaces with a rename.
    let placed = if moves_to_new_path {
        std::fs::hard_link(&staged, &path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                EditError::Stale(format!("a project file {} already exists", path.display()))
            }
            _ => EditError::Io(e.to_string()),
        })
    } else {
        std::fs::rename(&staged, &path).map_err(|e| EditError::Io(e.to_string()))
    };
    let _ = std::fs::remove_file(&staged);
    placed?;
    if let Some(old) = renamed_from {
        let _ = std::fs::remove_file(old);
    }
    Ok(revision(yaml.as_bytes()))
}

/// A project or service name as one half of a `project/service` key.
fn is_key_part(name: &str) -> bool {
    !name.contains('/') && is_plain_text(name)
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains('/') && is_plain_text(name)
}

/// No control, format (bidi, zero-width) or other invisible characters: names reach terminals and the app as they
/// are, so an escape sequence or a direction mark in one would act there (review S13).
fn is_plain_text(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{FEFF}')
                || ('\u{200B}'..='\u{200F}').contains(&c)
                || ('\u{202A}'..='\u{202E}').contains(&c)
                || ('\u{2060}'..='\u{206F}').contains(&c)
        })
}
