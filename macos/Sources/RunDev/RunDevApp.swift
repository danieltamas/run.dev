// The menu bar app: the store starts in init, the panel is a MenuBarExtra window, Settings is a scene.
import AppKit
import MacKit
import SwiftUI
import UserNotifications

struct RunDevApp: App {
    @NSApplicationDelegateAdaptor(LinkDelegate.self) private var links
    @State private var store: AppStore

    init() {
        let store = AppStore()
        _store = State(initialValue: store)
        LinkDelegate.store = store
        Task { @MainActor in
            await store.start()
            await store.about.check()
            Notifier.prepare()
            await store.refreshStar()
        }
        Task { @MainActor in
            // The shared release check: at most every 15 minutes (AboutModel backs off on 403 and 429).
            while true {
                try? await Task.sleep(for: .seconds(AboutModel.checkInterval))
                await store.about.check()
            }
        }
    }

    var body: some Scene {
        MenuBarExtra {
            PanelView(store: store)
                .houseScheme()
                .onAppear { store.panelVisible(true) }
                .onDisappear { store.panelVisible(false) }
        } label: {
            // How many URLs are live, beside the glyph, as RMJ shows its running jobs.
            HStack(spacing: 3) {
                MenuBarGlyph(alert: store.needsAttention, deploying: store.isDeploying)
                if store.upCount > 0 { Text("\(store.upCount)").font(.house.badge) }
            }
        }
        .menuBarExtraStyle(.window)

        Settings {
            SettingsView(store: store)
                .houseScheme()
        }
    }
}

/// The static template glyph, with a 6 pt crit dot when a service crashed or a deploy failed.
struct MenuBarGlyph: View {
    let alert: Bool
    let deploying: Bool

    var body: some View {
        Image(nsImage: Self.image(alert: alert, deploying: deploying))
    }

    static func image(alert: Bool, deploying: Bool = false) -> NSImage {
        let size = NSSize(width: Size.menuBarGlyph, height: Size.menuBarGlyph)
        // An upload arrow while any URL deploys, so a running deploy shows with the panel closed.
        let name = deploying ? "arrow.up.circle" : "bolt.horizontal.circle"
        let symbol = NSImage(systemSymbolName: name, accessibilityDescription: deploying ? "Run.dev, deploying" : "Run.dev") ?? NSImage()
        let image = NSImage(size: size, flipped: false) { rect in
            symbol.draw(in: rect.insetBy(dx: 1, dy: 1))
            if alert {
                NSColor.systemRed.setFill()
                NSBezierPath(ovalIn: NSRect(x: rect.maxX - 6, y: rect.maxY - 6, width: 6, height: 6)).fill()
            }
            return true
        }
        image.isTemplate = !alert
        return image
    }
}

/// Crash and deploy notices. Only a bundled app may ask: a bare binary has no bundle id and would crash.
@MainActor
enum Notifier {
    static var available: Bool { Bundle.main.bundleIdentifier != nil }

    static func prepare() {
        guard available else { return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    static func post(_ title: String, _ body: String) {
        guard available else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    }
}
