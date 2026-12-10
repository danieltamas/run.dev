import SwiftUI

/// The one frame every sheet uses: a title, a line on what it does, the content, and a footer where the way out
/// is on the left of the main action, both on the right edge. Constructed only by `houseSheet`.
public struct ModalFrame<Content: View>: View {
    public let title: String
    public var detail: String?
    public var width = Size.modalWidth
    @ViewBuilder public let content: Content
    public var footer: ModalFooter

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.xl) {
            VStack(alignment: .leading, spacing: Space.xs) {
                Text(title).font(.house.modalTitle).foregroundStyle(Theme.textPrimary)
                if let detail {
                    Text(detail).font(.house.body).foregroundStyle(Theme.textSecondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Space.l) { content }.frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.automatic)
            ModalFooterView(footer: footer)
        }
        .padding(Space.xxl)
        .frame(width: width)
        .frame(minHeight: 200, maxHeight: 640)
        .houseScheme()
    }
}

/// `secondary` (Cancel, Done) then `primary`, right-aligned in one row; the primary is the filled pill.
public struct ModalFooter {
    public struct Action {
        public let title: String
        public var disabled = false
        public let run: () -> Void

        public init(title: String, disabled: Bool = false, run: @escaping () -> Void) {
            self.title = title
            self.disabled = disabled
            self.run = run
        }
    }

    public var secondary: Action?
    public var primary: Action?

    public init(secondary: Action? = nil, primary: Action? = nil) {
        self.secondary = secondary
        self.primary = primary
    }
}

private struct ModalFooterView: View {
    public let footer: ModalFooter

    public var body: some View {
        HStack(spacing: Space.l) {
            Spacer()
            if let secondary = footer.secondary {
                PillButton(title: secondary.title, symbol: "xmark", prominent: false, disabled: secondary.disabled, action: secondary.run)
            }
            if let primary = footer.primary {
                PillButton(title: primary.title, symbol: "checkmark", disabled: primary.disabled, action: primary.run)
            }
        }
    }
}

extension ModalFrame {
    /// A frame around a view that is already built, for renders that measure the real sheet content.
    public init(title: String, detail: String? = nil, width: CGFloat = Size.modalWidth, content: Content, footer: ModalFooter) {
        self.title = title
        self.detail = detail
        self.width = width
        self.content = content
        self.footer = footer
    }

    public init(title: String, detail: String? = nil, width: CGFloat = Size.modalWidth, footer: ModalFooter,
         @ViewBuilder content: () -> Content) {
        self.title = title
        self.detail = detail
        self.width = width
        self.content = content()
        self.footer = footer
    }
}

extension View {
    /// The only sheet presenter: wraps the content in `ModalFrame` itself, so no view builds a frame of its own.
    public func houseSheet<Item: Identifiable, Content: View>(
        item: Binding<Item?>,
        title: @escaping (Item) -> String,
        detail: @escaping (Item) -> String? = { _ in nil },
        footer: @escaping (Item) -> ModalFooter,
        @ViewBuilder content: @escaping (Item) -> Content
    ) -> some View {
        sheet(item: item) { value in
            ModalFrameHost(title: title(value), detail: detail(value), footer: footer(value)) { content(value) }
        }
    }
}

private struct ModalFrameHost<Content: View>: View {
    public let title: String
    public let detail: String?
    public let footer: ModalFooter
    @ViewBuilder public let content: Content

    public var body: some View {
        ModalFrame(title: title, detail: detail, footer: footer) { content }
    }
}

/// A sheet as it looks while open, for the screenshots: the same frame `houseSheet` builds, with inert buttons.
@MainActor public func houseSheetShot<Content: View>(title: String, detail: String? = nil, primary: String,
                                   @ViewBuilder content: () -> Content) -> some View {
    ModalFrame(title: title, detail: detail, footer: ModalFooter(secondary: .init(title: "Cancel") {}, primary: .init(title: primary) {}),
               content: { content() })
}
