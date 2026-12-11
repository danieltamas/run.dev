// The message envelopes: `type` picks the message, and for an `event`, `kind` picks the body.
// Each payload struct decodes from the same JSON object (it ignores the tag key) and encodes
// into the same object, then the tag is added beside its keys.
import Foundation

enum TagKey: String, CodingKey { case type, kind }

private func tag(_ decoder: Decoder, _ key: TagKey) throws -> String {
    try decoder.container(keyedBy: TagKey.self).decode(String.self, forKey: key)
}

private func encode<T: Encodable>(_ payload: T, tag value: String, key: TagKey, to encoder: Encoder) throws {
    try payload.encode(to: encoder)
    var container = encoder.container(keyedBy: TagKey.self)
    try container.encode(value, forKey: key)
}

private struct UnknownTag: Error, CustomStringConvertible {
    let key: String, value: String
    var description: String { "unknown \(key) \(value)" }
}

public enum ClientMessage: Codable, Equatable, Sendable {
    case hello(ClientHello), subscribe(Topics), unsubscribe(Topics), getSnapshot(ReqOnly)
    case getLogs(GetLogs), action(ActionRequest), edit(EditRequest), testEvent(TestEvent), getStats(ReqOnly)

    public init(from decoder: Decoder) throws {
        switch try tag(decoder, .type) {
        case "hello": self = .hello(try ClientHello(from: decoder))
        case "subscribe": self = .subscribe(try Topics(from: decoder))
        case "unsubscribe": self = .unsubscribe(try Topics(from: decoder))
        case "get_snapshot": self = .getSnapshot(try ReqOnly(from: decoder))
        case "get_logs": self = .getLogs(try GetLogs(from: decoder))
        case "action": self = .action(try ActionRequest(from: decoder))
        case "edit": self = .edit(try EditRequest(from: decoder))
        case "test_event": self = .testEvent(try TestEvent(from: decoder))
        case "get_stats": self = .getStats(try ReqOnly(from: decoder))
        case let other: throw UnknownTag(key: "type", value: other)
        }
    }

    public func encode(to encoder: Encoder) throws {
        switch self {
        case .hello(let m): try RunDevCore.encode(m, tag: "hello", key: .type, to: encoder)
        case .subscribe(let m): try RunDevCore.encode(m, tag: "subscribe", key: .type, to: encoder)
        case .unsubscribe(let m): try RunDevCore.encode(m, tag: "unsubscribe", key: .type, to: encoder)
        case .getSnapshot(let m): try RunDevCore.encode(m, tag: "get_snapshot", key: .type, to: encoder)
        case .getLogs(let m): try RunDevCore.encode(m, tag: "get_logs", key: .type, to: encoder)
        case .action(let m): try RunDevCore.encode(m, tag: "action", key: .type, to: encoder)
        case .edit(let m): try RunDevCore.encode(m, tag: "edit", key: .type, to: encoder)
        case .testEvent(let m): try RunDevCore.encode(m, tag: "test_event", key: .type, to: encoder)
        case .getStats(let m): try RunDevCore.encode(m, tag: "get_stats", key: .type, to: encoder)
        }
    }
}

public struct ServiceEvent: Codable, Equatable, Sendable { public var project: String?; public var service: Service? }
public struct ProjectEvent: Codable, Equatable, Sendable { public var project: Project? }
public struct ProjectRemovedEvent: Codable, Equatable, Sendable { public var name: String? }
public struct ClientsEvent: Codable, Equatable, Sendable { public var clients: [ClientInfo]? }
public struct ActionEvent: Codable, Equatable, Sendable { public var action: ActionRecord? }
public struct DeployEvent: Codable, Equatable, Sendable { public var project: String?; public var service: String?; public var deploy: Deploy? }
public struct LogEvent: Codable, Equatable, Sendable { public var source: String?; public var lines: [LogLine]? }
public struct ResourcesEvent: Codable, Equatable, Sendable { public var services: [ResourceFigure]? }
public struct ProxyEvent: Codable, Equatable, Sendable { public var proxy: Proxy? }

public enum EventBody: Codable, Equatable, Sendable {
    case service(ServiceEvent), project(ProjectEvent), projectRemoved(ProjectRemovedEvent)
    case clients(ClientsEvent), action(ActionEvent), deploy(DeployEvent), log(LogEvent)
    case resources(ResourcesEvent), proxy(ProxyEvent)

    public init(from decoder: Decoder) throws {
        switch try tag(decoder, .kind) {
        case "service": self = .service(try ServiceEvent(from: decoder))
        case "project": self = .project(try ProjectEvent(from: decoder))
        case "project_removed": self = .projectRemoved(try ProjectRemovedEvent(from: decoder))
        case "clients": self = .clients(try ClientsEvent(from: decoder))
        case "action": self = .action(try ActionEvent(from: decoder))
        case "deploy": self = .deploy(try DeployEvent(from: decoder))
        case "log": self = .log(try LogEvent(from: decoder))
        case "resources": self = .resources(try ResourcesEvent(from: decoder))
        case "proxy": self = .proxy(try ProxyEvent(from: decoder))
        case let other: throw UnknownTag(key: "kind", value: other)
        }
    }

    public func encode(to encoder: Encoder) throws {
        switch self {
        case .service(let b): try RunDevCore.encode(b, tag: "service", key: .kind, to: encoder)
        case .project(let b): try RunDevCore.encode(b, tag: "project", key: .kind, to: encoder)
        case .projectRemoved(let b): try RunDevCore.encode(b, tag: "project_removed", key: .kind, to: encoder)
        case .clients(let b): try RunDevCore.encode(b, tag: "clients", key: .kind, to: encoder)
        case .action(let b): try RunDevCore.encode(b, tag: "action", key: .kind, to: encoder)
        case .deploy(let b): try RunDevCore.encode(b, tag: "deploy", key: .kind, to: encoder)
        case .log(let b): try RunDevCore.encode(b, tag: "log", key: .kind, to: encoder)
        case .resources(let b): try RunDevCore.encode(b, tag: "resources", key: .kind, to: encoder)
        case .proxy(let b): try RunDevCore.encode(b, tag: "proxy", key: .kind, to: encoder)
        }
    }
}

public struct Event: Codable, Equatable, Sendable {
    public var seq: Int
    public var body: EventBody
    private enum Keys: String, CodingKey { case seq }

    public init(from decoder: Decoder) throws {
        seq = try decoder.container(keyedBy: Keys.self).decode(Int.self, forKey: .seq)
        body = try EventBody(from: decoder)
    }

    public func encode(to encoder: Encoder) throws {
        try body.encode(to: encoder)
        var container = encoder.container(keyedBy: Keys.self)
        try container.encode(seq, forKey: .seq)
    }
}

public enum DaemonMessage: Codable, Equatable, Sendable {
    case hello(DaemonHello), snapshot(Snapshot), event(Event), ok(ReqOnly), actionRecord(ActionRecordReply)
    case deployPrepared(DeployPrepared), edited(Edited), logs(Logs), stats(Stats), error(ErrorReply)

    public init(from decoder: Decoder) throws {
        switch try tag(decoder, .type) {
        case "hello": self = .hello(try DaemonHello(from: decoder))
        case "snapshot": self = .snapshot(try Snapshot(from: decoder))
        case "event": self = .event(try Event(from: decoder))
        case "ok": self = .ok(try ReqOnly(from: decoder))
        case "action_record": self = .actionRecord(try ActionRecordReply(from: decoder))
        case "deploy_prepared": self = .deployPrepared(try DeployPrepared(from: decoder))
        case "edited": self = .edited(try Edited(from: decoder))
        case "logs": self = .logs(try Logs(from: decoder))
        case "stats": self = .stats(try Stats(from: decoder))
        case "error": self = .error(try ErrorReply(from: decoder))
        case let other: throw UnknownTag(key: "type", value: other)
        }
    }

    public func encode(to encoder: Encoder) throws {
        switch self {
        case .hello(let m): try RunDevCore.encode(m, tag: "hello", key: .type, to: encoder)
        case .snapshot(let m): try RunDevCore.encode(m, tag: "snapshot", key: .type, to: encoder)
        case .event(let m): try RunDevCore.encode(m, tag: "event", key: .type, to: encoder)
        case .ok(let m): try RunDevCore.encode(m, tag: "ok", key: .type, to: encoder)
        case .actionRecord(let m): try RunDevCore.encode(m, tag: "action_record", key: .type, to: encoder)
        case .deployPrepared(let m): try RunDevCore.encode(m, tag: "deploy_prepared", key: .type, to: encoder)
        case .edited(let m): try RunDevCore.encode(m, tag: "edited", key: .type, to: encoder)
        case .logs(let m): try RunDevCore.encode(m, tag: "logs", key: .type, to: encoder)
        case .stats(let m): try RunDevCore.encode(m, tag: "stats", key: .type, to: encoder)
        case .error(let m): try RunDevCore.encode(m, tag: "error", key: .type, to: encoder)
        }
    }
}

public enum ProtocolCodec {
    /// Decode a message and encode it again. Both sides send a `hello`, so the direction matters.
    public static func roundtrip(_ data: Data, fromDaemon: Bool) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        if fromDaemon {
            return try encoder.encode(try JSONDecoder().decode(DaemonMessage.self, from: data))
        }
        return try encoder.encode(try JSONDecoder().decode(ClientMessage.self, from: data))
    }
}
