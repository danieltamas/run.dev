import SwiftUI

/// The council ring as the in-session bento tile's footer: a fixed height, so the tile keeps its size.
public struct BentoRing<Ring: View>: View {
    @ViewBuilder public let ring: Ring

    public init(@ViewBuilder ring: () -> Ring) {
        self.ring = ring()
    }

    public var body: some View {
        ring.frame(width: Size.bentoRing, height: Size.bentoRing)
    }
}
