import AppKit
import MacKit
import SwiftUI
#if canImport(SwiftTerm)
import SwiftTerm

/// A real terminal (SwiftTerm) running `rundev shell <url>`: the same binary the app starts the daemon with, so
/// env and Cloak resolve in that process exactly as in the CLI (SECURITY.md rows 4 and 11).
struct ShellTerminal: NSViewRepresentable {
    let model: ShellModel
    let target: String

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeNSView(context: Context) -> LocalProcessTerminalView {
        let view = LocalProcessTerminalView(frame: .zero)
        view.processDelegate = context.coordinator
        view.font = NSFont.monospacedSystemFont(ofSize: 12.5, weight: .regular)
        view.nativeBackgroundColor = NSColor(Theme.canvas)
        view.nativeForegroundColor = NSColor(Theme.textPrimary)
        view.caretColor = NSColor(Theme.accent)
        var env = ProcessInfo.processInfo.environment
        env["TERM"] = "xterm-256color"
        env["COLORTERM"] = "truecolor"
        if env["LANG"] == nil { env["LANG"] = "en_US.UTF-8" }
        guard let binary = try? DaemonLauncher.binary() else {
            view.feed(text: "rundev was not found; reinstall Run.dev.\r\n")
            return view
        }
        view.startProcess(executable: binary, args: ["shell", target], environment: env.map { "\($0.key)=\($0.value)" },
                          currentDirectory: model.path.isEmpty ? nil : model.path)
        model.terminate = { [weak view] in view?.terminate() }
        DispatchQueue.main.async { view.window?.makeFirstResponder(view) }
        return view
    }

    func updateNSView(_ view: LocalProcessTerminalView, context: Context) {}

    final class Coordinator: NSObject, LocalProcessTerminalViewDelegate {
        let model: ShellModel
        init(model: ShellModel) { self.model = model }
        func sizeChanged(source: LocalProcessTerminalView, newCols: Int, newRows: Int) {}
        func setTerminalTitle(source: LocalProcessTerminalView, title: String) {}
        func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
        func processTerminated(source: TerminalView, exitCode: Int32?) {
            let model = self.model
            Task { @MainActor in model.shellExited = true }
        }
    }
}
#else
/// Without the terminal library the window still offers Terminal.app with the same env.
struct ShellTerminal: View {
    let model: ShellModel
    let target: String

    var body: some View {
        EmptyState(symbol: "terminal", title: "Terminal view not built in",
                   detail: "Use the Terminal button to open the same shell in Terminal.app.")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
#endif
