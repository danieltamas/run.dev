// Protocol 1.0 message types (docs/PROTOCOL.md), the Swift twin of src/protocol.rs.
// Every key is optional: synthesized Codable omits nil on encode, so a message decodes and
// re-encodes to the same JSON. Property names keep the wire's snake_case on purpose: a key
// strategy would also rewrite dictionary keys such as env names (LOG_LEVEL).
import Foundation

public struct Version: Codable, Equatable, Sendable { public var major: Int?; public var minor: Int? }

public struct ClientHello: Codable, Equatable, Sendable {
    public var req: Int?; public var `protocol`: Version?; public var client: String?
    public var version: String?; public var pid: Int?
}
public struct Topics: Codable, Equatable, Sendable { public var req: Int?; public var topics: [String]? }
public struct ReqOnly: Codable, Equatable, Sendable { public var req: Int? }
public struct GetLogs: Codable, Equatable, Sendable { public var req: Int?; public var source: String?; public var tail: Int? }
public struct Target: Codable, Equatable, Sendable { public var project: String?; public var service: String? }
public struct ActionArgs: Codable, Equatable, Sendable {
    public var token: String?; public var question: String?; public var path: String?; public var branch: String?
}
public struct ActionRequest: Codable, Equatable, Sendable {
    public var req: Int?; public var id: String?; public var action: String?
    public var target: Target?; public var args: ActionArgs?
}
public struct EditRequest: Codable, Equatable, Sendable {
    public var req: Int?; public var project: String?; public var revision: String?; public var config: ProjectConfig?
}
public struct TestEvent: Codable, Equatable, Sendable { public var req: Int?; public var event: String? }

public struct DeployStep: Codable, Equatable, Sendable { public var argv: [String]?; public var timeout_s: Int? }
public struct DeployConfig: Codable, Equatable, Sendable {
    public var branch: String?; public var env: String?; public var steps: [DeployStep]?
}
public struct ServiceConfig: Codable, Equatable, Sendable {
    public var path: String?; public var command: String?; public var port: Int?; public var subdomain: String?
    public var env: [String: String]?; public var node_version: String?
    /// How this service's repo deploys. Each URL is its own repo.
    public var deploy: DeployConfig?
}
public struct ProjectConfig: Codable, Equatable, Sendable {
    public var name: String?; public var domain: String?
    public var services: [String: ServiceConfig]?
    /// Legacy (0.4.0-0.4.5): a project-level deploy, used only by a project with one service.
    public var deploy: DeployConfig?
}

public struct DaemonHello: Codable, Equatable, Sendable {
    public var req: Int?; public var `protocol`: Version?; public var version: String?; public var pid: Int?
}
public struct DaemonInfo: Codable, Equatable, Sendable { public var version: String?; public var pid: Int?; public var started_ms: Int? }
public struct Proxy: Codable, Equatable, Sendable {
    public var http_port: Int?; public var https_port: Int?; public var state: String?; public var reason: String?
}
public struct ClientInfo: Codable, Equatable, Sendable { public var name: String?; public var pid: Int?; public var connected_ms: Int? }
public struct Service: Codable, Equatable, Sendable {
    public var name: String?; public var status: String?; public var pid: Int?; public var port: Int?
    public var domain: String?; public var started_ms: Int?; public var exit_code: Int?
    public var reason: String?; public var restarts: Int?
    /// The last or running deploy of this service.
    public var deploy: Deploy?
}
public struct Deploy: Codable, Equatable, Sendable {
    public var state: String?; public var started_ms: Int?; public var duration_ms: Int?
    public var exit_code: Int?; public var reason: String?
    /// Deploys of the service that started today, local time.
    public var count_today: Int?
}
public struct Project: Codable, Equatable, Sendable {
    public var name: String?; public var domain: String?; public var revision: String?
    public var config: ProjectConfig?; public var services: [Service]?
}
public struct PreviewService: Codable, Equatable, Sendable { public var name: String?; public var port: Int? }
public struct ActionResult: Codable, Equatable, Sendable {
    public var domain: String?; public var services: [PreviewService]?
    /// The text answer of `fix` and `diagnose`.
    public var answer: String?
    /// `setup_check`: the privileged helper (`current`, `outdated`, `missing`), mkcert and certificate expiry.
    public var helper: String?; public var mkcert: Bool?; public var certificates: [Certificate]?
}
public struct Certificate: Codable, Equatable, Sendable { public var domain: String?; public var expires: String? }
public struct ActionRecord: Codable, Equatable, Sendable {
    public var id: String?; public var action: String?; public var target: Target?; public var state: String?
    public var client: String?; public var started_ms: Int?; public var existing: Bool?
    public var finished_ms: Int?; public var reason: String?; public var result: ActionResult?
}
public struct Snapshot: Codable, Equatable, Sendable {
    public var req: Int?; public var seq: Int?; public var daemon: DaemonInfo?; public var proxy: Proxy?
    public var clients: [ClientInfo]?; public var projects: [Project]?; public var actions: [ActionRecord]?
}
public struct ActionRecordReply: Codable, Equatable, Sendable { public var req: Int?; public var action: ActionRecord? }
public struct DeployPrepared: Codable, Equatable, Sendable {
    public var req: Int?; public var token: String?; public var project: String?; public var service: String?
    public var branch: String?
    public var head: String?; public var commits: Int?; public var steps: [DeployStep]?; public var expires_ms: Int?
}
public struct Edited: Codable, Equatable, Sendable { public var req: Int?; public var project: String?; public var revision: String? }
public struct LogLine: Codable, Equatable, Sendable { public var ts_ms: Int?; public var stream: String?; public var text: String? }
public struct Logs: Codable, Equatable, Sendable { public var req: Int?; public var source: String?; public var lines: [LogLine]? }
public struct Stats: Codable, Equatable, Sendable { public var req: Int?; public var process_scans: Int?; public var cloak_exports: Int? }
public struct Reason: Codable, Equatable, Sendable { public var check: String?; public var message: String? }
public struct ErrorReply: Codable, Equatable, Sendable {
    public var req: Int?; public var code: String?; public var message: String?
    public var reasons: [Reason]?; public var snapshot: TaggedSnapshot?
}
public struct ResourceFigure: Codable, Equatable, Sendable { public var id: String?; public var cpu_permille: Int?; public var rss_bytes: Int? }

/// The snapshot inside a `stale` error is a whole message, so it keeps its `"type": "snapshot"`.
public struct TaggedSnapshot: Codable, Equatable, Sendable {
    public var snapshot: Snapshot
    public init(from decoder: Decoder) throws { snapshot = try Snapshot(from: decoder) }
    public func encode(to encoder: Encoder) throws {
        try snapshot.encode(to: encoder)
        var tag = encoder.container(keyedBy: TagKey.self)
        try tag.encode("snapshot", forKey: .type)
    }
}
