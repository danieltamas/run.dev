import SwiftUI

/// The one place a press starts a Task. The press holds `id` in `inFlight` while the action runs, so the button
/// shows it and a second press meanwhile is nothing. Ids are stable per target (`stop:<run>`, `ask:<seat>`), so
/// the same action offered twice shares one state. The press guard refuses a `Task` anywhere else in `Views/`.
public struct AsyncPress<Content: View>: View {
    @Environment(\.inFlight) private var shared
    @State private var local = InFlightActions()
    public let id: String
    public let action: () async -> Void
    @ViewBuilder public let content: (_ running: Bool, _ press: @escaping () -> Void) -> Content

    public init(id: String, action: @escaping () async -> Void, @ViewBuilder content: @escaping (_ running: Bool, _ press: @escaping () -> Void) -> Content) {
        self.id = id
        self.action = action
        self.content = content
    }

    public var body: some View {
        let inFlight = shared ?? local
        return content(inFlight.isRunning(id)) {
            Task { await inFlight.perform(id) { await action() } }
        }
    }
}

/// A PillButton whose press awaits: dimmed, renamed and unpressable until the action returns.
public struct AsyncPillButton: View {
    public let title: String
    public var runningTitle: String?
    public var symbol = "arrow.up.right"
    public var prominent = true
    public var disabled = false
    public let id: String
    public let action: () async -> Void

    public init(title: String, runningTitle: String? = nil, symbol: String = "arrow.up.right", prominent: Bool = true, disabled: Bool = false, id: String, action: @escaping () async -> Void) {
        self.title = title
        self.runningTitle = runningTitle
        self.symbol = symbol
        self.prominent = prominent
        self.disabled = disabled
        self.id = id
        self.action = action
    }

    public var body: some View {
        AsyncPress(id: id, action: action) { running, press in
            PillButton(title: running ? runningTitle ?? title : title, symbol: symbol, prominent: prominent,
                       disabled: disabled || running, action: press)
        }
    }
}

/// An IconButton whose press awaits: dimmed and unpressable until the action returns.
public struct AsyncIconButton: View {
    public let symbol: String
    public let help: String
    public var tint: Color = Theme.textSecondary
    public var disabled = false
    public let id: String
    public let action: () async -> Void

    public init(symbol: String, help: String, tint: Color = Theme.textSecondary, disabled: Bool = false, id: String, action: @escaping () async -> Void) {
        self.symbol = symbol
        self.help = help
        self.tint = tint
        self.disabled = disabled
        self.id = id
        self.action = action
    }

    public var body: some View {
        AsyncPress(id: id, action: action) { running, press in
            IconButton(symbol: symbol, help: help, tint: tint, action: press)
                .disabled(disabled || running)
                .opacity(disabled || running ? 0.4 : 1)
        }
    }
}
