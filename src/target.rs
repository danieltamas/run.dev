//! What a CLI argument names. A project is only the group of URLs one company runs; each URL is a
//! service with its own repo. So `rundev up|down|logs|shell|deploy` take a URL (`digitap.eu`,
//! `https://digitap.eu/`), a `project/service` pair, or a project name for all of its URLs.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Named {
    Project(String),
    Service { project: String, service: String },
}

impl Named {
    /// The protocol `target` object.
    pub fn target(&self) -> Value {
        match self {
            Named::Project(project) => serde_json::json!({"project": project}),
            Named::Service { project, service } => {
                serde_json::json!({"project": project, "service": service})
            }
        }
    }

    /// `project` or `project/service`: the id suffix and the log source suffix.
    pub fn id(&self) -> String {
        match self {
            Named::Project(project) => project.clone(),
            Named::Service { project, service } => format!("{project}/{service}"),
        }
    }
}

/// Reduce a URL to the host the snapshot reports: no scheme, path, port or trailing dot, lower case.
fn host_of(arg: &str) -> String {
    let rest = arg.trim();
    let rest = rest.split_once("://").map_or(rest, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host
        .rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map_or(host, |(h, _)| h);
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// Resolve `arg` against a `get_snapshot` reply: a `project/service` pair, a project name, or a URL matched
/// against each service's domain (or a service named like it). It names exactly one thing or it is refused:
/// `deploy` acts on what this returns, so a guess could ship another repo (review 2026-12-11, finding 3).
pub fn resolve(snapshot: &Value, arg: &str) -> Result<Named, String> {
    let projects: Vec<&Value> = snapshot["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let services = |p: &Value| p["services"].as_array().cloned().unwrap_or_default();
    // A known project before the slash makes this a pair, never a URL with a path.
    if let Some((project, service)) = arg.split_once('/').filter(|_| !arg.contains("://")) {
        if let Some(p) = projects.iter().find(|p| p["name"] == project) {
            return if services(p).iter().any(|s| s["name"] == service) {
                Ok(Named::Service {
                    project: project.to_string(),
                    service: service.to_string(),
                })
            } else {
                Err(format!("{project} has no service {service}"))
            };
        }
    }
    let mut found = url_matches(&projects, arg);
    if let Some(project) = projects.iter().find(|p| p["name"] == arg) {
        // The same name as one of its own URLs (a one-URL project named after it) is not ambiguous.
        let own = services(project).len() == 1
            && found
                .iter()
                .all(|n| matches!(n, Named::Service { project, .. } if project == arg));
        return if found.is_empty() || own {
            Ok(Named::Project(arg.to_string()))
        } else {
            Err(format!(
                "{arg} is both a project and a URL of {}; use project/service",
                found[0].id()
            ))
        };
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!("no project or URL named {arg}")),
        _ => Err(format!(
            "{arg} matches {} services: {}; use project/service",
            found.len(),
            found.iter().map(Named::id).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Every service whose domain, or whose name, is the host of `arg`.
fn url_matches(projects: &[&Value], arg: &str) -> Vec<Named> {
    let host = host_of(arg);
    let mut found = vec![];
    if host.is_empty() {
        return found;
    }
    for project in projects {
        for service in project["services"].as_array().into_iter().flatten() {
            let domain = service["domain"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let name = service["name"].as_str().unwrap_or_default();
            if domain == host || name.to_ascii_lowercase() == host {
                found.push(Named::Service {
                    project: project["name"].as_str().unwrap_or_default().to_string(),
                    service: name.to_string(),
                });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot() -> Value {
        json!({"projects": [
            {"name": "DIGITAP", "services": [
                {"name": "digitap.eu", "domain": "digitap.eu"},
                {"name": "web", "domain": "carpathlabs.ro"}]},
            {"name": "harbor", "services": [{"name": "api", "domain": "api.harbor.local"}]}
        ]})
    }

    fn service(project: &str, service: &str) -> Named {
        Named::Service {
            project: project.into(),
            service: service.into(),
        }
    }

    #[test]
    fn resolves_each_form() {
        let s = snapshot();
        let cases = [
            ("DIGITAP", Named::Project("DIGITAP".into())),
            ("harbor/api", service("harbor", "api")),
            ("carpathlabs.ro", service("DIGITAP", "web")),
            ("https://Carpathlabs.ro/", service("DIGITAP", "web")),
            (
                "http://api.harbor.local:1111/health?x=1",
                service("harbor", "api"),
            ),
            ("digitap.eu", service("DIGITAP", "digitap.eu")),
        ];
        for (arg, want) in cases {
            assert_eq!(resolve(&s, arg), Ok(want), "{arg}");
        }
    }

    #[test]
    fn unknown_names_are_refused() {
        assert!(resolve(&snapshot(), "nowhere.ro").is_err());
        assert!(resolve(&snapshot(), "").is_err());
        assert!(resolve(&snapshot(), "harbor/web").is_err());
    }

    // Review 2026-12-11, finding 3: a name that could mean two things is refused, never guessed.
    #[test]
    fn collisions_are_refused_not_guessed() {
        let s = json!({"projects": [
            {"name": "shop.ro", "services": [{"name": "api", "domain": "api.shop.ro"},
                                             {"name": "site", "domain": "shop.ro"}]},
            {"name": "solo.ro", "services": [{"name": "solo.ro", "domain": "solo.ro"}]},
            {"name": "other", "services": [{"name": "x", "domain": "taken.ro"}]},
            {"name": "taken.ro", "services": [{"name": "y", "domain": "y.local"}]}
        ]});
        // A project named like another project's URL.
        assert!(resolve(&s, "taken.ro").is_err());
        // A typo after a known project never falls back to that project's apex URL.
        assert!(resolve(&s, "shop.ro/ap1").is_err());
        // A one-URL project named after its own URL is that project.
        assert_eq!(resolve(&s, "solo.ro"), Ok(Named::Project("solo.ro".into())));
        // A multi-URL project whose apex URL shares its name is ambiguous.
        assert!(resolve(&s, "shop.ro").is_err());
        assert_eq!(
            resolve(&s, "https://api.shop.ro/"),
            Ok(service("shop.ro", "api"))
        );
    }
}
