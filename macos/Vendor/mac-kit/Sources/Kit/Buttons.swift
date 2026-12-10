import SwiftUI

/// A round, light-weight icon button for toolbars and rows.
public struct IconButton: View {
    public let symbol: String
    public let help: String
    public var tint: Color = Theme.textSecondary
    public let action: () -> Void
    @State private var hovering = false

    public init(symbol: String, help: String, tint: Color = Theme.textSecondary, action: @escaping () -> Void) {
        self.symbol = symbol
        self.help = help
        self.tint = tint
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: Size.iconButton * 0.46, weight: .regular))
                .foregroundStyle(hovering ? Theme.textPrimary : tint)
                .frame(width: Size.iconButton, height: Size.iconButton)
                .background(Theme.wash.opacity(hovering ? 0.10 : 0.05), in: Circle())
                .overlay(Circle().strokeBorder(Theme.hairline, lineWidth: 0.5))
                .contentShape(Circle())
        }
        .buttonStyle(PressStyle(scale: 0.9, hit: AnyShape(Circle()), lift: 0))
        .onHover { hovering in withAnimation(Motion.snappy) { self.hovering = hovering } }
        .help(help)
    }
}

/// A pill button with its trailing icon in a disc of its own, flush with the right edge. Exactly `Size.control` tall.
public struct PillButton: View {
    public let title: String
    public var symbol = "arrow.up.right"
    public var prominent = true
    public var disabled = false
    public let action: () -> Void
    /// Also off when a parent says `.disabled(...)`: it looks off either way.
    @Environment(\.isEnabled) private var isEnabled
    @State private var hovering = false

    public init(title: String, symbol: String = "arrow.up.right", prominent: Bool = true, disabled: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.symbol = symbol
        self.prominent = prominent
        self.disabled = disabled
        self.action = action
    }

    private static let disc = Size.control - 8

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Text(title).font(.house.control).lineLimit(1)
                Image(systemName: symbol)
                    .font(.system(size: 9.5, weight: .bold))
                    .frame(width: Self.disc, height: Self.disc)
                    .background((prominent ? Theme.canvas : Theme.wash).opacity(prominent ? 0.18 : 0.08), in: Circle())
                    .offset(x: hovering ? 1.5 : 0, y: hovering ? -1 : 0)
                    .scaleEffect(hovering ? 1.06 : 1)
            }
            .padding(.leading, Space.panelInset)
            .padding(.trailing, Space.xs)
            .frame(height: Size.control)
            .foregroundStyle(prominent ? Theme.canvas : Theme.textPrimary)
            .background {
                if prominent { Capsule().fill(Theme.brand) } else { Capsule().fill(Theme.wash.opacity(Theme.opacity.wash)) }
            }
            .overlay(Capsule().strokeBorder(prominent ? Color.white.opacity(0.25) : Theme.wash.opacity(0.08), lineWidth: 0.5))
            .contentShape(Capsule())
            .fixedSize()
        }
        .buttonStyle(PressStyle(scale: 0.97, hit: AnyShape(Capsule()), lift: 0))
        .opacity(disabled || !isEnabled ? 0.4 : 1)
        .disabled(disabled)
        .onHover { hovering in withAnimation(Motion.snappy) { self.hovering = hovering && isEnabled && !disabled } }
    }
}
