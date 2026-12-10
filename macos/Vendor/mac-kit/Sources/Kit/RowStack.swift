import SwiftUI

/// The pill under a list whose remote has more rows: its title, whether the owner of the list is fetching now,
/// and what a press does. The press id is stable per list (`more:<slug>`).
public struct RowStackMore {
    public let id: String
    public let title: String
    public var loading = false
    public let action: () async -> Void

    public init(id: String, title: String, loading: Bool = false, action: @escaping () async -> Void) {
        self.id = id
        self.title = title
        self.loading = loading
        self.action = action
    }
}

/// The scrolling column every tab uses, rows rising in on first show. A page at a time, so a long history never
/// builds hundreds of rows nobody scrolls to.
public struct RowStack<Item: Identifiable, Row: View, Header: View>: View {
    public static var page: Int { 25 }
    public let items: [Item]
    public let row: (Item) -> Row
    public let header: () -> Header
    /// Once every local item is shown: a pill with this title that fetches more. Nil when the list is complete.
    public var more: RowStackMore?
    public var footer: AnyView?
    /// Space kept under the last row, so a floating action over the list never covers it.
    public var clearance: CGFloat
    @Environment(\.stillImage) private var stillImage
    @State private var shown = Self.page

    public init(items: [Item], more: RowStackMore? = nil, footer: AnyView? = nil, clearance: CGFloat = 0,
         @ViewBuilder row: @escaping (Item) -> Row, @ViewBuilder header: @escaping () -> Header) {
        self.items = items
        self.more = more
        self.footer = footer
        self.clearance = clearance
        self.row = row
        self.header = header
    }

    // No side inset of its own: it sits in the panel's middle column, which already holds `Space.panelInset`.
    public var body: some View {
        if stillImage {
            VStack(spacing: Space.m) { rows }.padding(.bottom, clearance)
                .frame(minHeight: 0, maxHeight: .infinity, alignment: .top).clipped()
        } else {
            ScrollView {
                LazyVStack(spacing: Space.m) { rows }.padding(.bottom, clearance)
            }
            .scrollIndicators(.never)
        }
    }

    @ViewBuilder private var rows: some View {
        header()
        ForEach(Array(items.prefix(shown).enumerated()), id: \.element.id) { index, item in
            row(item).riseIn(index)
        }
        if items.count > shown {
            PillButton(title: "Show \(min(Self.page, items.count - shown)) more of \(items.count - shown)",
                       symbol: "chevron.down", prominent: false) {
                withAnimation(Motion.spring) { shown += Self.page }
            }
            .padding(.top, Space.xs)
        } else if let more {
            AsyncPillButton(title: more.loading ? "Loading..." : more.title, runningTitle: "Loading...",
                            symbol: "arrow.down.circle", prominent: false, disabled: more.loading, id: more.id) {
                await more.action()
                withAnimation(Motion.spring) { shown = max(shown, items.count) + Self.page * 2 }
            }
            .padding(.top, Space.xs)
        }
        if let footer { footer }
    }
}
