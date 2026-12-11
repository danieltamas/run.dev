//! Protocol 1.0 message types (docs/PROTOCOL.md). Encoding rules: no `null` (an absent value is an
//! omitted key), integers only, lowercase snake_case enum values. Every optional key is
//! `Option` + `skip_serializing_if`, so a message decodes and re-encodes to the same JSON.
//! The Swift twin lives in `macos/Sources/RunDevCore/Protocol.swift`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! message {
    ($(#[$meta:meta])* $name:ident { $($(#[$fmeta:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub struct $name {
            $($(#[$fmeta])* #[serde(default, skip_serializing_if = "Option::is_none")] pub $field: Option<$ty>,)*
        }
    };
}

message!(Version {
    major: u64,
    minor: u64
});

message!(ClientHello {
    req: u64,
    protocol: Version,
    client: String,
    version: String,
    pid: u64
});
message!(Topics { req: u64, topics: Vec<String> });
message!(ReqOnly { req: u64 });
message!(GetLogs {
    req: u64,
    source: String,
    tail: u64
});
message!(Target {
    project: String,
    service: String
});
message!(ActionArgs {
    token: String,
    question: String,
    path: String,
    branch: String
});
message!(ActionRequest {
    req: u64,
    id: String,
    action: String,
    target: Target,
    args: ActionArgs
});
message!(EditRequest {
    req: u64,
    project: String,
    revision: String,
    config: ProjectConfig
});
message!(TestEvent {
    req: u64,
    /// `screen_lock` or `sleep`.
    event: String,
});

message!(DeployStep { argv: Vec<String>, timeout_s: u64 });
message!(DeployConfig { branch: String, env: String, steps: Vec<DeployStep> });
message!(ServiceConfig {
    path: String,
    command: String,
    port: u64,
    subdomain: String,
    env: BTreeMap<String, String>,
    node_version: String,
    deploy: DeployConfig,
});
message!(ProjectConfig { name: String, domain: String, services: BTreeMap<String, ServiceConfig>, deploy: DeployConfig });

message!(DaemonHello {
    req: u64,
    protocol: Version,
    version: String,
    pid: u64
});
message!(DaemonInfo {
    version: String,
    pid: u64,
    started_ms: u64
});
message!(Proxy {
    http_port: u64,
    https_port: u64,
    state: String,
    reason: String
});
message!(Client {
    name: String,
    pid: u64,
    connected_ms: u64
});
message!(Service {
    name: String,
    status: String,
    pid: u64,
    port: u64,
    domain: String,
    started_ms: u64,
    exit_code: i64,
    reason: String,
    restarts: u64,
    deploy: Deploy,
});
message!(Deploy {
    state: String,
    started_ms: u64,
    duration_ms: u64,
    exit_code: i64,
    reason: String
});
message!(Project {
    name: String,
    domain: String,
    revision: String,
    config: ProjectConfig,
    services: Vec<Service>,
});
message!(PreviewService {
    name: String,
    port: u64
});
message!(ActionResult {
    domain: String,
    services: Vec<PreviewService>,
    /// The text answer of `fix` and `diagnose`.
    answer: String,
});
message!(ActionRecord {
    id: String,
    action: String,
    target: Target,
    state: String,
    client: String,
    started_ms: u64,
    existing: bool,
    finished_ms: u64,
    reason: String,
    result: ActionResult,
});
message!(Snapshot {
    req: u64,
    seq: u64,
    daemon: DaemonInfo,
    proxy: Proxy,
    clients: Vec<Client>,
    projects: Vec<Project>,
    actions: Vec<ActionRecord>,
});
message!(ActionRecordReply {
    req: u64,
    action: ActionRecord
});
message!(DeployPrepared {
    req: u64,
    token: String,
    project: String,
    service: String,
    branch: String,
    head: String,
    commits: u64,
    steps: Vec<DeployStep>,
    expires_ms: u64,
});
message!(Edited {
    req: u64,
    project: String,
    revision: String
});
message!(LogLine {
    ts_ms: u64,
    stream: String,
    text: String
});
message!(Logs { req: u64, source: String, lines: Vec<LogLine> });
message!(Stats {
    req: u64,
    process_scans: u64,
    cloak_exports: u64
});
message!(Reason {
    check: String,
    message: String
});
message!(ErrorReply {
    req: u64,
    code: String,
    message: String,
    reasons: Vec<Reason>,
    /// A `stale` error carries the current snapshot as a whole message, `type` included.
    snapshot: Box<DaemonMessage>,
});
message!(ResourceFigure {
    id: String,
    cpu_permille: u64,
    rss_bytes: u64
});

/// `event` bodies, tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventBody {
    Service(ServiceEvent),
    Project(ProjectEvent),
    ProjectRemoved(ProjectRemovedEvent),
    Clients(ClientsEvent),
    Action(ActionEvent),
    Deploy(DeployEvent),
    Log(LogEvent),
    Resources(ResourcesEvent),
    Proxy(ProxyEvent),
}

message!(ServiceEvent {
    project: String,
    service: Service
});
message!(ProjectEvent { project: Project });
message!(ProjectRemovedEvent { name: String });
message!(ClientsEvent { clients: Vec<Client> });
message!(ActionEvent {
    action: ActionRecord
});
message!(DeployEvent {
    project: String,
    service: String,
    deploy: Deploy
});
message!(LogEvent { source: String, lines: Vec<LogLine> });
message!(ResourcesEvent { services: Vec<ResourceFigure> });
message!(ProxyEvent { proxy: Proxy });

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    #[serde(flatten)]
    pub body: EventBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello(ClientHello),
    Subscribe(Topics),
    Unsubscribe(Topics),
    GetSnapshot(ReqOnly),
    GetLogs(GetLogs),
    Action(ActionRequest),
    Edit(EditRequest),
    TestEvent(TestEvent),
    GetStats(ReqOnly),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMessage {
    Hello(DaemonHello),
    Snapshot(Snapshot),
    Event(Event),
    Ok(ReqOnly),
    ActionRecord(ActionRecordReply),
    DeployPrepared(DeployPrepared),
    Edited(Edited),
    Logs(Logs),
    Stats(Stats),
    Error(ErrorReply),
}

/// Decode a message and encode it again. The direction matters: both sides send a `hello`.
pub fn roundtrip(text: &str, from_daemon: bool) -> Result<serde_json::Value, String> {
    let encoded = if from_daemon {
        serde_json::to_value(
            serde_json::from_str::<DaemonMessage>(text).map_err(|e| e.to_string())?,
        )
    } else {
        serde_json::to_value(
            serde_json::from_str::<ClientMessage>(text).map_err(|e| e.to_string())?,
        )
    };
    encoded.map_err(|e| e.to_string())
}
