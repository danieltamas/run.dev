import SwiftUI

/// One tile of the panel's bento: an eyebrow, a number, a line under it.
public struct BentoTile<Footer: View>: View {
    public let eyebrow: String
    public let value: String
    public var tint: Color = Theme.textPrimary
    public var big = false
    @ViewBuilder public let footer: Footer

    public init(eyebrow: String, value: String, tint: Color = Theme.textPrimary, big: Bool = false, @ViewBuilder footer: () -> Footer) {
        self.eyebrow = eyebrow
        self.value = value
        self.tint = tint
        self.big = big
        self.footer = footer()
    }

    public var body: some View {
        Bezel(radius: Radius.smallCard, glow: big ? tint : nil) {
            VStack(alignment: .leading, spacing: Space.xs) {
                Eyebrow(text: eyebrow)
                Text(value).font(big ? .house.statValue : .house.statSmall).foregroundStyle(big ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(tint))
                    .lineLimit(1).minimumScaleFactor(0.7)
                footer
                if big { Spacer(minLength: 0) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(Space.l)
        }
    }
}

/// The three-tile block under the header: "Needs you" on the left, two small tiles stacked on the right.
public struct Bento<Big: View, Top: View, Bottom: View>: View {
    @ViewBuilder public let big: Big
    @ViewBuilder public let top: Top
    @ViewBuilder public let bottom: Bottom

    public init(@ViewBuilder big: () -> Big, @ViewBuilder top: () -> Top, @ViewBuilder bottom: () -> Bottom) {
        self.big = big()
        self.top = top()
        self.bottom = bottom()
    }

    public static var height: CGFloat { 140 }

    public var body: some View {
        HStack(spacing: Space.m) {
            big.frame(maxWidth: .infinity)
            VStack(spacing: Space.m) { top; bottom }.frame(width: 140)
        }
        .frame(height: Self.height)
    }
}
