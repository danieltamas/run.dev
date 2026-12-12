import MacKit
import SwiftUI

/// One line of an in-panel menu: an icon in its own colour and a title, or a divider.
struct MenuEntry: Identifiable {
    var id: String { title }
    let title: String
    var symbol = ""
    var tint: Color? = nil
    var disabled = false
    var divider = false
    var action: () -> Void = {}

    static func divider(_ key: String) -> MenuEntry { MenuEntry(title: "divider:\(key)", divider: true) }
}

/// The open menu: which button opened it and what it lists. Kept on the store so one menu is open at a time.
@MainActor
struct OpenMenu {
    let id: String
    let entries: [MenuEntry]
    var width: CGFloat = 220
}

/// Where each menu button sits, collected at the panel root so the menu draws above every row and the scroll view.
struct MenuAnchorKey: PreferenceKey {
    static let defaultValue: [String: Anchor<CGRect>] = [:]
    static func reduce(value: inout [String: Anchor<CGRect>], nextValue: () -> [String: Anchor<CGRect>]) {
        value.merge(nextValue()) { $1 }
    }
}

/// The one actions button on a row: a 28 pt disc like `IconButton`. It opens its menu inside the panel; an NSMenu
/// would open outside it and cannot colour its icons.
struct ActionsMenu: View {
    let store: AppStore
    let id: String
    let help: String
    let entries: () -> [MenuEntry]
    @State private var hovering = false

    var body: some View {
        let open = store.openMenu?.id == id
        Button {
            store.openMenu = open ? nil : OpenMenu(id: id, entries: entries())
        } label: {
            Image(systemName: "ellipsis")
                .font(.system(size: Size.iconButton * 0.46, weight: .semibold))
                .foregroundStyle(hovering || open ? Theme.textPrimary : Theme.textSecondary)
                .frame(width: Size.iconButton, height: Size.iconButton)
                .background(Theme.wash.opacity(hovering || open ? 0.12 : 0.05), in: Circle())
                .overlay(Circle().strokeBorder(open ? Theme.accent.opacity(0.6) : Theme.hairline, lineWidth: open ? 1 : 0.5))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .fixedSize()
        .onHover { hovering = $0 }
        .help(help)
        .anchorPreference(key: MenuAnchorKey.self, value: .bounds) { [id: $0] }
    }
}

/// Draws the open menu under its button, or above it when the panel ends first; a tap anywhere else closes it.
struct PanelMenuLayer: View {
    let store: AppStore
    let anchors: [String: Anchor<CGRect>]

    var body: some View {
        if let menu = store.openMenu, let anchor = anchors[menu.id] {
            GeometryReader { proxy in
                let button = proxy[anchor]
                let room = (below: proxy.size.height - button.maxY - Space.s, above: button.minY - Space.s)
                let full = Self.height(menu.entries)
                // Under the button when it fits, else on the side with more room; a list taller than both scrolls.
                let down = full <= room.below || room.below >= room.above
                let height = min(full, down ? room.below : room.above)
                let top = down ? button.maxY + Space.xs : button.minY - Space.xs - height
                let left = min(max(Space.xs, button.maxX - menu.width), proxy.size.width - menu.width - Space.xs)
                ZStack(alignment: .topLeading) {
                    Color.black.opacity(0.001)
                        .contentShape(Rectangle())
                        .onTapGesture { store.openMenu = nil }
                    MenuCard(entries: menu.entries, scrolls: height < full) { entry in
                        store.openMenu = nil
                        entry.action()
                    }
                    .frame(width: menu.width, height: height)
                    .offset(x: left, y: top)
                    .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .topTrailing)))
                }
            }
        }
    }

    static let rowHeight: CGFloat = 28
    static let dividerHeight: CGFloat = 9

    static func height(_ entries: [MenuEntry]) -> CGFloat {
        entries.reduce(Space.s * 2) { $0 + ($1.divider ? dividerHeight : rowHeight) }
    }
}

private struct MenuCard: View {
    let entries: [MenuEntry]
    let scrolls: Bool
    let choose: (MenuEntry) -> Void

    var body: some View {
        ScrollView(.vertical) { list }
            .scrollDisabled(!scrolls)
            .scrollIndicators(scrolls ? .automatic : .never)
            .background(Theme.canvas, in: RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
            .clipShape(RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).strokeBorder(Theme.hairline, lineWidth: 0.5))
            .shadow(color: .black.opacity(0.35), radius: 14, y: 6)
    }

    private var list: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(entries) { entry in
                if entry.divider {
                    Rectangle().fill(Theme.hairline).frame(height: 0.5)
                        .padding(.vertical, (PanelMenuLayer.dividerHeight - 0.5) / 2)
                        .padding(.horizontal, Space.m)
                } else {
                    MenuLine(entry: entry) { choose(entry) }
                }
            }
        }
        .padding(Space.s)
    }
}

private struct MenuLine: View {
    let entry: MenuEntry
    let press: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: press) {
            HStack(spacing: Space.m) {
                Image(systemName: entry.symbol)
                    .font(.house.metaStrong)
                    .foregroundStyle(entry.tint ?? Theme.textSecondary)
                    .frame(width: 20, height: 20)
                    .background((entry.tint ?? Theme.textSecondary).opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.tile, style: .continuous))
                Text(entry.title).font(.house.body).foregroundStyle(Theme.textPrimary).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, Space.s)
            .frame(height: PanelMenuLayer.rowHeight)
            .background(Theme.wash.opacity(hovering ? 0.10 : 0), in: RoundedRectangle(cornerRadius: Radius.row, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(entry.disabled)
        .opacity(entry.disabled ? 0.45 : 1)
        .onHover { hovering = $0 }
        .probe("menu-entry", row: entry.title)
    }
}

/// A filter pill that opens an in-panel menu, such as the domain picker of the Logs tab.
struct MenuPill: View {
    let store: AppStore
    let id: String
    let title: String
    let symbol: String
    let active: Bool
    let entries: () -> [MenuEntry]

    var body: some View {
        let open = store.openMenu?.id == id
        Button {
            store.openMenu = open ? nil : OpenMenu(id: id, entries: entries(), width: 240)
        } label: {
            HStack(spacing: Space.xs) {
                Image(systemName: symbol).font(.house.eyebrow)
                Text(title).font(.house.badge).lineLimit(1).truncationMode(.middle)
                Image(systemName: "chevron.down").font(.house.eyebrow)
            }
            .foregroundStyle(active ? Theme.accent : Theme.textSecondary)
            .padding(.horizontal, Space.m)
            .frame(height: Size.chip + Space.xs)
            .background((active ? Theme.accent : Theme.wash).opacity(active ? 0.14 : 0.05), in: Capsule())
            .overlay(Capsule().strokeBorder(active || open ? Theme.accent.opacity(0.5) : Theme.hairline, lineWidth: 0.5))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .frame(maxWidth: 150)
        .fixedSize(horizontal: false, vertical: true)
        .anchorPreference(key: MenuAnchorKey.self, value: .bounds) { [id: $0] }
    }
}
