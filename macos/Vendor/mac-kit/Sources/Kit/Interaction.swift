import AppKit
import SwiftUI

/// What every clickable thing does: the hand over its whole area, a lift on hover, a sink and dim while pressed.
/// `hit` is the clickable area (the whole rectangle unless the label is a circle or a capsule).
public struct PressStyle: ButtonStyle {
    public var scale: CGFloat = 0.96
    public var hit = AnyShape(Rectangle())
    public var lift: Double = 0.12

    public init(scale: CGFloat = 0.96, hit: AnyShape = AnyShape(Rectangle()), lift: Double = 0.12) {
        self.scale = scale
        self.hit = hit
        self.lift = lift
    }

    public func makeBody(configuration: Configuration) -> some View {
        PressBody(configuration: configuration, scale: scale, hit: hit, lift: lift)
    }
}

private struct PressBody: View {
    public let configuration: ButtonStyle.Configuration
    public let scale: CGFloat
    public let hit: AnyShape
    public let lift: Double
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled

    public var body: some View {
        let pressed = configuration.isPressed && isEnabled
        configuration.label
            .contentShape(hit)
            .overlay { hit.fill(Color.white.opacity(hovering && isEnabled && !pressed ? lift * 0.6 : 0)).allowsHitTesting(false) }
            .opacity(pressed ? 0.72 : 1)
            .scaleEffect(pressed ? scale : 1)
            .animation(Motion.snappy, value: pressed)
            .animation(Motion.snappy, value: hovering)
            .onHover { hovering = $0 }
            .pointingHandCursor(isEnabled)
    }
}

/// A row-wide button: a wash behind the whole row on hover, a deeper one while pressed.
public struct RowPressStyle: ButtonStyle {
    public func makeBody(configuration: Configuration) -> some View {
        RowPressBody(configuration: configuration)
    }
}

private struct RowPressBody: View {
    public let configuration: ButtonStyle.Configuration
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled

    public var body: some View {
        let wash = configuration.isPressed ? 0.10 : hovering ? 0.05 : 0.0
        configuration.label
            .contentShape(Rectangle())
            .background(Theme.wash.opacity(isEnabled ? wash : 0), in: RoundedRectangle(cornerRadius: Radius.row, style: .continuous))
            .animation(Motion.snappy, value: wash)
            .onHover { hovering = $0 }
            .pointingHandCursor(isEnabled)
    }
}

extension View {
    /// The hand over anything clickable. On macOS 15 SwiftUI owns the cursor; before that it is set on every move.
    @ViewBuilder
    public func pointingHandCursor(_ enabled: Bool = true) -> some View {
        if #available(macOS 15, *) {
            pointerStyle(enabled ? .link : nil)
        } else {
            onContinuousHover { phase in
                guard enabled else { return }
                switch phase {
                case .active: NSCursor.pointingHand.set()
                case .ended: NSCursor.arrow.set()
                }
            }
        }
    }
}

/// A text-only action ("Reset", "Turn on"): a padded target, so the hand covers more than the letters.
public struct LinkButton: View {
    public let title: String
    public var tint: Color = Theme.accent
    public let action: () -> Void

    public init(title: String, tint: Color = Theme.accent, action: @escaping () -> Void) {
        self.title = title
        self.tint = tint
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Text(title).font(.house.meta).foregroundStyle(tint).lineLimit(1)
                .padding(.horizontal, Space.s).padding(.vertical, 5)
        }
        .buttonStyle(PressStyle(scale: 0.97))
    }
}

/// The compact button for an action inside a row or card: a bordered capsule at the control height.
/// Destructive ones are a quiet red outline, the same weight as the plain ones; plain accent text is only for a
/// link that goes somewhere (`LinkButton`). `width` fixes the button so a column of them lines up.
public struct ChipButton: View {
    public let title: String
    public var destructive = false
    /// The one action a card wants most: tinted with the accent instead of the neutral wash.
    public var prominent = false
    public var symbol: String?
    public var width: CGFloat?
    public let action: () -> Void

    public init(title: String, destructive: Bool = false, prominent: Bool = false, symbol: String? = nil, width: CGFloat? = nil, action: @escaping () -> Void) {
        self.title = title
        self.destructive = destructive
        self.prominent = prominent
        self.symbol = symbol
        self.width = width
        self.action = action
    }

    public var body: some View {
        let tint = destructive ? Theme.crit : prominent ? Theme.accent : Theme.textPrimary
        Button(action: action) {
            HStack(spacing: Space.xs) {
                if let symbol { Image(systemName: symbol).font(.house.badge) }
                Text(title).font(.house.control).lineLimit(1)
            }
                .foregroundStyle(tint)
                .padding(.horizontal, 11)
                .frame(width: width, height: Size.control)
                .background(tint.opacity(destructive ? Theme.opacity.faint : Theme.opacity.wash), in: Capsule())
                .overlay(Capsule().strokeBorder(tint.opacity(destructive ? 0.3 : 0.14), lineWidth: 0.5))
                .contentShape(Capsule())
                .fixedSize()
        }
        .buttonStyle(PressStyle(scale: 0.96, hit: AnyShape(Capsule())))
    }
}
