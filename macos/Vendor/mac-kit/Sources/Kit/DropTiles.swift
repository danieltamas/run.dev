import SwiftUI

/// A tile that can be dragged onto a `DropCard` by its string payload, or pressed to do the same: drag is never the
/// only way. `selected` draws the accent rail; `dimmed` greys a tile that cannot be used yet.
public struct DropTile<Content: View>: View {
    public let payload: String
    public var selected = false
    public var dimmed = false
    public let action: (() -> Void)?
    @ViewBuilder public let content: Content

    public init(payload: String, selected: Bool = false, dimmed: Bool = false, action: (() -> Void)?, @ViewBuilder content: () -> Content) {
        self.payload = payload
        self.selected = selected
        self.dimmed = dimmed
        self.action = action
        self.content = content()
    }

    public var body: some View {
        HoverCard(accent: selected ? Theme.accent : nil, action: dimmed ? nil : action) { content }
            .opacity(dimmed ? Theme.opacity.dim : 1)
            .draggable(payload) {
                // The drag preview is the payload's name, so the tile itself stays put and readable.
                Chip(text: payload, color: Theme.accent, style: .filled)
            }
            .disabled(dimmed)
    }
}

/// A card that takes `DropTile` payloads: its border lights while a tile hovers over it. `accept` gets each dropped
/// payload; the store decides what it means (a council member, a route caller).
public struct DropCard<Content: View>: View {
    public let title: String
    public var detail: String?
    public let accept: (String) -> Void
    @ViewBuilder public let content: Content
    @State private var targeted = false

    public init(title: String, detail: String? = nil, accept: @escaping (String) -> Void, @ViewBuilder content: () -> Content) {
        self.title = title
        self.detail = detail
        self.accept = accept
        self.content = content()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            Text(title).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
            if let detail {
                Text(detail).font(.house.meta).foregroundStyle(Theme.textTertiary).fixedSize(horizontal: false, vertical: true)
            }
            content
        }
        .padding(Space.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.core, in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .strokeBorder(targeted ? Theme.accent : Theme.hairline, style: StrokeStyle(lineWidth: targeted ? 1.5 : 0.75, dash: targeted ? [] : [4, 3]))
        }
        .dropDestination(for: String.self) { items, _ in
            items.forEach(accept)
            return !items.isEmpty
        } isTargeted: { targeted = $0 }
        .animation(Motion.snappy, value: targeted)
    }
}
