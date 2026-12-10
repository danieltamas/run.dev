// The app's link to `rundev daemon`: one Unix socket, NDJSON both ways (docs/PROTOCOL.md "Transport").
// Requests carry a `req` number; the reply with the same `req` resumes the caller. Everything else
// (hello, snapshots, events) goes to `onMessage`. Foundation only: no UI imports in RunDevCore.
import Darwin
import Foundation

public struct DaemonError: Error, CustomStringConvertible, Sendable {
    public let description: String
    public init(_ text: String) { description = text }
}

/// Where the daemon lives: `RUNDEV_HOME`, else the config dir the CLI uses on macOS.
public func rundevHome(_ environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
    if let home = environment["RUNDEV_HOME"], !home.isEmpty { return URL(fileURLWithPath: home) }
    let base = FileManager.default.homeDirectoryForCurrentUser
    return base.appendingPathComponent("Library/Application Support/rundev")
}

public final class DaemonConnection: @unchecked Sendable {
    public let socketPath: String
    private let lock = NSLock()
    private var fd: Int32 = -1
    private var nextReq = 0
    private var pending: [Int: CheckedContinuation<DaemonMessage, Error>] = [:]
    private var handler: (@Sendable (DaemonMessage) -> Void)?
    private var closedHandler: (@Sendable () -> Void)?
    /// The daemon's hello: `connect` returns only after it arrives with protocol major 1 (review C19).
    private var helloSeen = DispatchSemaphore(value: 0)
    private var daemonMajor: Int?

    public init(home: URL = rundevHome()) {
        socketPath = home.appendingPathComponent("rundev.sock").path
    }

    /// Connects, sends `hello` as `client` and waits for the daemon's hello. A daemon of another protocol major is
    /// refused before any request can go out. Messages the daemon sends unasked go to `onMessage`.
    public func connect(client: String, version: String, onMessage: @escaping @Sendable (DaemonMessage) -> Void,
                        onClose: @escaping @Sendable () -> Void) throws {
        let socket = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard socket >= 0 else { throw DaemonError("cannot create a socket") }
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(socketPath.utf8)
        guard bytes.count < MemoryLayout.size(ofValue: address.sun_path) else {
            Darwin.close(socket)
            throw DaemonError("socket path too long: \(socketPath)")
        }
        withUnsafeMutableBytes(of: &address.sun_path) { buffer in
            for (index, byte) in bytes.enumerated() { buffer[index] = byte }
        }
        let size = socklen_t(MemoryLayout<sockaddr_un>.size)
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { Darwin.connect(socket, $0, size) }
        }
        guard connected == 0 else {
            Darwin.close(socket)
            throw DaemonError("rundev daemon is not running (\(socketPath))")
        }
        // A fresh handshake per attempt: a hello or a close from an earlier attempt must not answer this one.
        let seen = DispatchSemaphore(value: 0)
        lock.withLock {
            fd = socket
            handler = onMessage
            closedHandler = onClose
            helloSeen = seen
            daemonMajor = nil
        }
        let reader = Thread { [weak self] in self?.readLoop(socket) }
        reader.name = "rundev-daemon-reader"
        reader.start()
        try send(["type": "hello", "protocol": ["major": 1, "minor": 0], "client": client, "version": version,
                  "pid": Int(getpid())])
        let answered = seen.wait(timeout: .now() + .seconds(3)) == .success
        let major = lock.withLock { daemonMajor }
        guard answered, major == 1 else {
            close()
            throw DaemonError(major.map { "the rundev daemon speaks protocol \($0); update Run.dev" }
                ?? "the rundev daemon did not answer hello")
        }
    }

    public func close() {
        let socket = lock.withLock { () -> Int32 in
            let value = fd
            fd = -1
            return value
        }
        if socket >= 0 { Darwin.shutdown(socket, SHUT_RDWR); Darwin.close(socket) }
    }

    /// Sends a request and waits for the reply that carries its `req`.
    public func request(_ body: sending [String: Any]) async throws -> DaemonMessage {
        try await withCheckedThrowingContinuation { continuation in
            let req = lock.withLock { () -> Int in
                nextReq += 1
                pending[nextReq] = continuation
                return nextReq
            }
            var message = body
            message["req"] = req
            do { try send(message) } catch {
                if let waiting = lock.withLock({ pending.removeValue(forKey: req) }) { waiting.resume(throwing: error) }
            }
        }
    }

    private func send(_ message: [String: Any]) throws {
        var data = try JSONSerialization.data(withJSONObject: message, options: [.sortedKeys])
        data.append(0x0A)
        let socket = lock.withLock { fd }
        guard socket >= 0 else { throw DaemonError("not connected to the daemon") }
        try lock.withLock {
            try data.withUnsafeBytes { buffer in
                var offset = 0
                while offset < buffer.count {
                    let written = Darwin.write(socket, buffer.baseAddress! + offset, buffer.count - offset)
                    if written <= 0 { throw DaemonError("the daemon closed the connection") }
                    offset += written
                }
            }
        }
    }

    private func readLoop(_ socket: Int32) {
        var buffer = Data()
        var chunk = [UInt8](repeating: 0, count: 65536)
        while true {
            let count = Darwin.read(socket, &chunk, chunk.count)
            if count <= 0 { break }
            buffer.append(contentsOf: chunk[0..<count])
            while let newline = buffer.firstIndex(of: 0x0A) {
                let line = buffer[buffer.startIndex..<newline]
                buffer = Data(buffer[buffer.index(after: newline)...])
                deliver(Data(line))
            }
        }
        let (waiting, closed) = lock.withLock { () -> ([CheckedContinuation<DaemonMessage, Error>], (@Sendable () -> Void)?) in
            let all = Array(pending.values)
            pending.removeAll()
            return (all, closedHandler)
        }
        for continuation in waiting { continuation.resume(throwing: DaemonError("the daemon closed the connection")) }
        // The reader owns the descriptor it read from: closed once here, unless `close()` already took it (review C18).
        let (owned, seen) = lock.withLock { () -> (Bool, DispatchSemaphore) in
            let owned = fd == socket
            if owned { fd = -1 }
            return (owned, helloSeen)
        }
        if owned { Darwin.close(socket) }
        seen.signal() // a connect still waiting for hello fails now, not after its timeout
        closed?()
    }

    private func deliver(_ line: Data) {
        let object = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any]
        let type = object?["type"] as? String
        // Read before decoding: a hello of another major may not decode, and must still end the wait.
        if type == "hello" {
            let major = (object?["protocol"] as? [String: Any])?["major"] as? Int
            let seen = lock.withLock { () -> DispatchSemaphore in
                daemonMajor = major
                return helloSeen
            }
            seen.signal()
        }
        guard let message = try? JSONDecoder().decode(DaemonMessage.self, from: line) else { return }
        if type != "event", type != "hello", let req = object?["req"] as? Int,
           let waiting = lock.withLock({ pending.removeValue(forKey: req) }) {
            waiting.resume(returning: message)
            return
        }
        let handle = lock.withLock { handler }
        handle?(message)
    }
}
