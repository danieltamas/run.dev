import AppKit
import SwiftUI

extension View {
    /// Sets `panelVisible` from the window this view is in: false when the window is closed, hidden or fully covered,
    /// so the panel's scenes stop (docs/DESIGN.md "Pause and reduce").
    public func trackPanelVisibility() -> some View { modifier(PanelVisibilityTracker()) }
}

private struct PanelVisibilityTracker: ViewModifier {
    @State private var visible = false

    public func body(content: Content) -> some View {
        content
            .environment(\.panelVisible, visible)
            .background(WindowWatcher { visible = $0 })
    }
}

private struct WindowWatcher: NSViewRepresentable {
    public let changed: (Bool) -> Void

    public func makeNSView(context: Context) -> WatcherView {
        let view = WatcherView()
        view.changed = changed
        return view
    }

    public func updateNSView(_ view: WatcherView, context: Context) { view.changed = changed }
}

private final class WatcherView: NSView {
    public var changed: ((Bool) -> Void)?
    private var observers: [NSObjectProtocol] = []

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        guard let window else { report(false); return }
        let names: [Notification.Name] = [NSWindow.didChangeOcclusionStateNotification, NSWindow.willCloseNotification,
                                          NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification]
        for name in names {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.report(self?.isOnScreen ?? false) }
            })
        }
        report(isOnScreen)
    }

    private var isOnScreen: Bool {
        guard let window else { return false }
        return window.isVisible && !window.isMiniaturized && window.occlusionState.contains(.visible)
    }

    private func report(_ visible: Bool) { changed?(visible) }

    public override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if newWindow == nil { observers.forEach(NotificationCenter.default.removeObserver); observers = [] }
    }
}
