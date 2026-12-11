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

/// One connection attempt. A link connects once: a retry takes a new link, so a reader of an earlier attempt can
/// never drain, signal or close a later one (perf audit 2026-12-11, #3 and #4).
public final class DaemonConnection: @unchecked Sendable {
    public let socketPath: String
    /// The longest a request waits for its reply; a daemon that holds a request forever must not hold the caller.
    public static let requestTimeout: Duration = .seconds(30)
    /// The longest frame read: a snapshot of many projects stays far under it, a stream without newlines does not.
    static let frameLimit = 16 << 20

    private let lock = NSLock()
    /// Writes are serialised on their own lock, so a slow write never blocks a reply or `close()`.
    private let writeLock = NSLock()
    private var fd: Int32 = -1
    private var closing = false
    private var used = false
    /// A write the daemon does not drain within this fails instead of blocking its caller and every later send.
    static let sendTimeout = timeval(tv_sec: 5, tv_usec: 0)
    private var nextReq = 0
    private var pending: [Int: CheckedContinuation<DaemonMessage, Error>] = [:]
    private var handler: (@Sendable (DaemonMessage) -> Void)?
    private var closedHandler: (@Sendable () -> Void)?
    /// The daemon's hello: `connect` returns only after it arrives with protocol major 1 (review C19).
    private let helloSeen = DispatchSemaphore(value: 0)
    private var daemonMajor: Int?
    private let decoder = JSONDecoder()

    public init(home: URL = rundevHome()) {
        socketPath = home.appendingPathComponent("rundev.sock").path
    }

    /// Connects, sends `hello` as `client` and waits for the daemon's hello. A daemon of another protocol major is
    /// refused before any request can go out. Messages the daemon sends unasked go to `onMessage`.
    public func connect(client: String, version: String, onMessage: @escaping @Sendable (DaemonMessage) -> Void,
                        onClose: @escaping @Sendable () -> Void) throws {
        let fresh = lock.withLock { () -> Bool in
            defer { used = true }
            return !used
        }
        guard fresh else { throw DaemonError("a daemon link connects once; make a new one") }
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
        var timeout = Self.sendTimeout
        setsockopt(socket, SOL_SOCKET, SO_SNDTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        // A write after `close()` shut the socket must fail with EPIPE, not raise SIGPIPE and end the app.
        var on: Int32 = 1
        setsockopt(socket, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        lock.withLock {
            fd = socket
            handler = onMessage
            closedHandler = onClose
        }
        let reader = Thread { [self] in readLoop(socket) }
        reader.name = "rundev-daemon-reader"
        reader.start()
        try send(["type": "hello", "protocol": ["major": 1, "minor": 0], "client": client, "version": version,
                  "pid": Int(getpid())])
        let answered = helloSeen.wait(timeout: .now() + .seconds(3)) == .success
        let major = lock.withLock { daemonMajor }
        guard answered, major == 1 else {
            close()
            throw DaemonError(major.map { "the rundev daemon speaks protocol \($0); update Run.dev" }
                ?? "the rundev daemon did not answer hello")
        }
    }

    /// True until the socket is shut or the daemon closed it.
    public var isOpen: Bool { lock.withLock { fd >= 0 && !closing } }

    /// Shuts the socket: the reader then ends, fails every waiting request, closes the descriptor and reports the
    /// close. Only the reader closes the descriptor, after its last read and under the write lock, so its number is
    /// never reused while an old read or write could still touch it (perf audit 2, #1).
    public func close() {
        let socket = lock.withLock { () -> Int32 in
            closing = true
            return fd
        }
        if socket >= 0 { Darwin.shutdown(socket, SHUT_RDWR) }
    }

    /// Sends a request and waits for the reply that carries its `req`, at most `requestTimeout`.
    public func request(_ body: sending [String: Any]) async throws -> DaemonMessage {
        let req = lock.withLock { () -> Int in
            nextReq += 1
            return nextReq
        }
        var message = body
        message["req"] = req
        let timeout = Task { [weak self] in
            try await Task.sleep(for: Self.requestTimeout)
            self?.finish(req, with: .failure(DaemonError("the rundev daemon did not answer in time")))
        }
        defer { timeout.cancel() }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                // A cancel that came before this point found nothing to finish: never send it at all.
                if Task.isCancelled {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                lock.withLock { pending[req] = continuation }
                do { try send(message) } catch { finish(req, with: .failure(error)) }
            }
        } onCancel: {
            finish(req, with: .failure(CancellationError()))
        }
    }

    /// Resumes a waiting request once: whichever comes first (reply, timeout, cancel, close) wins.
    private func finish(_ req: Int, with result: Result<DaemonMessage, Error>) {
        lock.withLock { pending.removeValue(forKey: req) }?.resume(with: result)
    }

    private func send(_ message: [String: Any]) throws {
        var data = try JSONSerialization.data(withJSONObject: message, options: [.sortedKeys])
        data.append(0x0A)
        try writeLock.withLock {
            // Read under the write lock: the reader closes the descriptor under it too, so it is still ours here.
            let socket = lock.withLock { closing ? -1 : fd }
            guard socket >= 0 else { throw DaemonError("not connected to the daemon") }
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
        var buffer = [UInt8]()
        var chunk = [UInt8](repeating: 0, count: 65536)
        reading: while true {
            let count = Darwin.read(socket, &chunk, chunk.count)
            if count <= 0 { break }
            // Only the new bytes can hold the next newline: earlier ones were scanned already.
            var scanFrom = buffer.count
            buffer.append(contentsOf: chunk[0..<count])
            var start = 0
            while let newline = buffer[scanFrom...].firstIndex(of: 0x0A) {
                autoreleasepool { deliver(buffer[start..<newline]) }
                start = newline + 1
                scanFrom = start
            }
            buffer.removeFirst(start)
            if buffer.count > Self.frameLimit { break reading }
        }
        // The reader owns the descriptor: it closes it once, here, with no write in progress (review C18).
        let (waiting, closed) = writeLock.withLock { () -> ([CheckedContinuation<DaemonMessage, Error>], (@Sendable () -> Void)?) in
            let state = lock.withLock { () -> ([CheckedContinuation<DaemonMessage, Error>], (@Sendable () -> Void)?) in
                let all = Array(pending.values)
                pending.removeAll()
                fd = -1
                closing = true
                return (all, closedHandler)
            }
            Darwin.close(socket)
            return state
        }
        for continuation in waiting { continuation.resume(throwing: DaemonError("the daemon closed the connection")) }
        helloSeen.signal() // a connect still waiting for hello fails now, not after its timeout
        closed?()
    }

    /// The fields every frame is routed by; decoded before the full message, since a hello of another major may
    /// not decode as a whole and must still end the wait.
    private struct Envelope: Decodable {
        struct Version: Decodable { let major: Int? }
        let type: String?
        let req: Int?
        let `protocol`: Version?
    }

    private func deliver(_ line: ArraySlice<UInt8>) {
        let data = Data(line)
        let envelope = try? decoder.decode(Envelope.self, from: data)
        if envelope?.type == "hello" {
            lock.withLock { daemonMajor = envelope?.protocol?.major }
            helloSeen.signal()
        }
        let decoded = Result { try decoder.decode(DaemonMessage.self, from: data) }
        if envelope?.type != "event", envelope?.type != "hello", let req = envelope?.req {
            // A reply that does not decode still ends its request, as an error, instead of leaving it waiting.
            finish(req, with: decoded.mapError { _ in DaemonError("the rundev daemon sent a reply this app cannot read") })
            return
        }
        guard case .success(let message) = decoded else { return }
        let handle = lock.withLock { handler }
        handle?(message)
    }
}
