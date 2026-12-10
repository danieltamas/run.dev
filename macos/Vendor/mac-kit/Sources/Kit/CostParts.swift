import AppKit
import SwiftUI

/// The cost text of the Costs pane: dollars, two to four decimals, digits that do not shift as they change.
public struct Money: View {
    public let value: Decimal
    public var font = Font.house.control

    public init(value: Decimal, font: Font = Font.house.control) {
        self.value = value
        self.font = font
    }

    /// The same text as a string, for a caption.
    public static func text(_ value: Decimal) -> String {
        value.formatted(.currency(code: "USD").precision(.fractionLength(2...4)).locale(Locale(identifier: "en_US")))
    }

    public var body: some View {
        Text(Self.text(value))
            .font(font).monospacedDigit().foregroundStyle(Theme.textPrimary)
    }
}

/// A capsule meter: how much of the whole one row is. Fixed height, so rows never change it.
public struct ShareBar: View {
    public let share: Double

    public init(share: Double) {
        self.share = share
    }

    public var body: some View {
        GeometryReader { proxy in
            Capsule().fill(Theme.wash.opacity(Theme.opacity.wash))
                .overlay(alignment: .leading) {
                    Capsule().fill(Theme.brand).frame(width: max(Size.shareBarMin, proxy.size.width * min(max(share, 0), 1)))
                }
        }
        .frame(height: Size.shareBar)
    }
}

/// One bar per day, scaled to the dearest, every bar a button. The strip's height never changes with the data.
public struct BarStrip: View {
    public struct Bar: Identifiable, Hashable {
        public let id: String
        /// 0...1 of the strip's height.
        public let share: Double
        public let today: Bool
        public let lit: Bool
        /// False for a day nothing ran: drawn faint.
        public let filled: Bool
        public let help: String

        public init(id: String, share: Double, today: Bool, lit: Bool, filled: Bool, help: String) {
            self.id = id
            self.share = share
            self.today = today
            self.lit = lit
            self.filled = filled
            self.help = help
        }
    }

    public let bars: [Bar]
    public let onSelect: (Int) -> Void
    public var onHover: (Int?) -> Void = { _ in }

    public init(bars: [Bar], onSelect: @escaping (Int) -> Void, onHover: @escaping (Int?) -> Void = { _ in }) {
        self.bars = bars
        self.onSelect = onSelect
        self.onHover = onHover
    }

    public var body: some View {
        HStack(alignment: .bottom, spacing: Space.xxs) {
            ForEach(Array(bars.enumerated()), id: \.element.id) { index, bar in
                Button { onSelect(index) } label: {
                    VStack(spacing: 0) {
                        Spacer(minLength: 0)
                        RoundedRectangle(cornerRadius: Radius.bezel, style: .continuous)
                            .fill(fill(bar))
                            .frame(height: max(Size.barMin, Size.barStrip * min(max(bar.share, 0), 1)))
                    }
                    .frame(maxWidth: .infinity)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .onHover { inside in withAnimation(Motion.snappy) { onHover(inside ? index : nil) } }
                .help(bar.help)
            }
        }
        .frame(height: Size.barStrip)
    }

    private func fill(_ bar: Bar) -> AnyShapeStyle {
        if bar.lit { return AnyShapeStyle(Theme.brand) }
        if bar.today { return AnyShapeStyle(Theme.ok) }
        return AnyShapeStyle(Theme.accent.opacity(bar.filled ? Theme.opacity.dim : Theme.opacity.tint))
    }
}

/// Wraps its children onto as many lines as the width needs; each line is as tall as its tallest child.
public struct FlowLayout: Layout {
    public var spacing: CGFloat = Space.s

    public init(spacing: CGFloat = Space.s) {
        self.spacing = spacing
    }

    public func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        // Offered no width, it wraps at a paragraph's width, so a row of chips never sets the natural width of its pane.
        arrange(width: proposal.width ?? Size.paragraph, subviews: subviews).size
    }

    public func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let placed = arrange(width: bounds.width, subviews: subviews)
        for (subview, origin) in zip(subviews, placed.origins) {
            subview.place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y), proposal: .unspecified)
        }
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> (size: CGSize, origins: [CGPoint]) {
        var origins: [CGPoint] = []
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, widest: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0
                y += line + spacing
                line = 0
            }
            origins.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            line = max(line, size.height)
            widest = max(widest, x - spacing)
        }
        return (CGSize(width: min(widest, width.isFinite ? width : widest), height: y + line), origins)
    }
}

/// One attached file as a tile: the picture itself for an image, a document glyph and the name for anything else, and a remove control.
public struct AttachmentTile: View {
    public let name: String
    public let thumbnail: NSImage?
    public let remove: () -> Void

    public init(name: String, thumbnail: NSImage?, remove: @escaping () -> Void) {
        self.name = name
        self.thumbnail = thumbnail
        self.remove = remove
    }

    public var body: some View {
        ZStack(alignment: .topTrailing) {
            Group {
                if let thumbnail {
                    Image(nsImage: thumbnail).resizable().scaledToFill()
                } else {
                    VStack(spacing: Space.xxs) {
                        Image(systemName: "doc").font(.house.rowTitle).foregroundStyle(Theme.textSecondary)
                        Text(name).font(.house.eyebrow).foregroundStyle(Theme.textTertiary).lineLimit(1).truncationMode(.middle)
                    }
                    .padding(Space.xs)
                }
            }
            .frame(width: Size.attachment, height: Size.attachment)
            .background(Theme.canvas.opacity(Theme.opacity.dim), in: RoundedRectangle(cornerRadius: Radius.row, style: .continuous))
            .clipShape(RoundedRectangle(cornerRadius: Radius.row, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.row, style: .continuous).strokeBorder(Theme.hairline, lineWidth: 0.5))
            Button(action: remove) {
                Image(systemName: "xmark").font(.house.eyebrow).foregroundStyle(Theme.textPrimary).padding(Space.xs)
                    .background(Theme.canvas.opacity(Theme.opacity.dim), in: Circle())
            }
            .buttonStyle(.plain).padding(Space.xxs).accessibilityLabel("Remove \(name)")
        }
        .help(name)
    }
}
