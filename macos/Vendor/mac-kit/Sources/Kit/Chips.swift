import SwiftUI

/// A small capsule label. `filled` is for what is mine or needs me; `tinted` for the rest.
public struct Chip: View {
    public enum Style { case filled, tinted, outline, dashed }

    public let text: String
    public var symbol: String?
    public var color: Color = Theme.unknown
    public var style: Style = .tinted

    public init(text: String, symbol: String? = nil, color: Color = Theme.unknown, style: Style = .tinted) {
        self.text = text
        self.symbol = symbol
        self.color = color
        self.style = style
    }

    public var body: some View {
        HStack(spacing: Space.xs) {
            if let symbol { Image(systemName: symbol).font(.system(size: 8.5, weight: .semibold)) }
            Text(text).font(.house.badge).lineLimit(1)
        }
        // A control's label never wraps or truncates: the content around it yields instead.
        .fixedSize()
        .padding(.horizontal, Space.m)
        .frame(height: Size.chip)
        .foregroundStyle(style == .filled ? Theme.canvas : color)
        .background {
            switch style {
            case .filled: Capsule().fill(color)
            case .tinted: Capsule().fill(color.opacity(Theme.opacity.tint))
            case .outline: Capsule().strokeBorder(color.opacity(0.45), lineWidth: 0.75)
            case .dashed: Capsule().strokeBorder(color.opacity(0.7), style: StrokeStyle(lineWidth: 0.9, dash: [2.5, 2]))
            }
        }
    }
}

/// A microscopic uppercase label above a value or section.
public struct Eyebrow: View {
    public let text: String
    public var color: Color = Theme.textTertiary

    public init(text: String, color: Color = Theme.textTertiary) {
        self.text = text
        self.color = color
    }

    public var body: some View {
        Text(text.uppercased()).font(.house.eyebrow).tracking(1.4).foregroundStyle(color)
    }
}

/// A status glyph in its own tinted disc.
public struct GlyphDisc: View {
    public let symbol: String
    public let color: Color
    public var size: CGFloat = Size.iconButton

    public init(symbol: String, color: Color, size: CGFloat = Size.iconButton) {
        self.symbol = symbol
        self.color = color
        self.size = size
    }

    public var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.42, weight: .medium))
            .foregroundStyle(color)
            .frame(width: size, height: size)
            .background(color.opacity(0.13), in: Circle())
            .overlay(Circle().strokeBorder(color.opacity(0.22), lineWidth: 0.5))
    }
}

/// A panel filter: an outlined capsule, tinted in the accent while it is the one in force.
public struct FilterChip: View {
    public let title: String
    public let selected: Bool
    public let action: () -> Void

    public init(title: String, selected: Bool, action: @escaping () -> Void) {
        self.title = title
        self.selected = selected
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Chip(text: title, color: selected ? Theme.accent : Theme.textSecondary, style: selected ? .tinted : .outline)
        }
        .buttonStyle(PressStyle(scale: 0.97, hit: AnyShape(Capsule()), lift: 0.08))
    }
}
