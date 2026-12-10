import AppKit
import SwiftUI

/// The pane's title block: an eyebrow in the pane's colour, the title, one line on what it does.
public struct PaneHeader: View {
    public let symbol: String
    public let eyebrow: String
    public let color: Color
    public let title: String
    public let detail: String

    public init(symbol: String, eyebrow: String, color: Color, title: String, detail: String) {
        self.symbol = symbol
        self.eyebrow = eyebrow
        self.color = color
        self.title = title
        self.detail = detail
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.s) {
                Image(systemName: symbol).font(.system(size: 9, weight: .semibold))
                Eyebrow(text: eyebrow, color: color)
            }
            .foregroundStyle(color)
            .padding(.horizontal, 9).padding(.vertical, 3)
            .background(color.opacity(0.1), in: Capsule())
            Text(title).font(.house.paneTitle).foregroundStyle(Theme.textPrimary)
            Text(detail).font(.house.body).foregroundStyle(Theme.textSecondary).paragraph()
        }
    }
}

/// The grid every pane follows: rows keep a fixed height, the control sits on the right edge, and the pieces of a
/// control (field, unit, reset) have the same widths in every row, so their edges line up down the card.
public enum SettingsMetrics {
    public static let rowInset: CGFloat = 8
    public static let rowHeight = Size.settingsRow
    public static let fieldWidth: CGFloat = 84
    public static let wideFieldWidth: CGFloat = 168
    public static let unitWidth: CGFloat = 168
    public static let resetWidth: CGFloat = 52
    /// A status row's trailing columns: the badge, then the button, the same in every row of a card.
    public static let statusWidth: CGFloat = 96
    public static let actionWidth: CGFloat = 92
}

/// A name on the left, its control on the right, on one baseline-centred line.
public struct SettingsRow<Control: View>: View {
    public let title: String
    public var detail: String?
    @ViewBuilder public let control: Control

    public init(title: String, detail: String? = nil, @ViewBuilder control: () -> Control) {
        self.title = title
        self.detail = detail
        self.control = control()
    }

    public var body: some View {
        HStack(spacing: Space.l) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(title).font(.house.body.weight(.medium)).foregroundStyle(Theme.textPrimary).lineLimit(1)
                if let detail { Text(detail).font(.house.meta).foregroundStyle(Theme.textTertiary) }
            }
            Spacer(minLength: Space.l)
            control
        }
        .frame(minHeight: SettingsMetrics.rowHeight)
    }
}

/// A row that opens something: the whole row is the button, with a wash and the hand on hover.
public struct PressRow<Content: View>: View {
    public let label: String
    public let action: () -> Void
    @ViewBuilder public let content: Content

    public init(label: String, action: @escaping () -> Void, @ViewBuilder content: () -> Content) {
        self.label = label
        self.action = action
        self.content = content()
    }

    public var body: some View {
        Button(action: action) { content.padding(.horizontal, SettingsMetrics.rowInset) }
            .buttonStyle(RowPressStyle())
            .padding(.horizontal, -SettingsMetrics.rowInset)
            .accessibilityLabel(label)
    }
}

/// A hairline between the rows of one card.
public struct RowDivider: View {

    public init() {}
    public var body: some View { Rectangle().fill(Theme.hairline).frame(height: 0.5) }
}

/// One setting: its name and why it matters on the left of the card, the control below.
/// `mark` puts a vendor's mark before the title, `accessory` a chip or two at the trailing edge of the header.
public struct SettingsCard<Content: View, Accessory: View>: View {
    public let title: String
    public var detail: String?
    public var mark: String?
    @ViewBuilder public let accessory: Accessory
    @ViewBuilder public let content: Content

    public init(title: String, detail: String? = nil, mark: String? = nil,
         @ViewBuilder accessory: () -> Accessory, @ViewBuilder content: () -> Content) {
        self.title = title
        self.detail = detail
        self.mark = mark
        self.accessory = accessory()
        self.content = content()
    }

    public var body: some View {
        Bezel {
            VStack(alignment: .leading, spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: Space.s) {
                        if let mark { VendorMark(vendor: mark) }
                        Text(title).font(.house.rowTitle).foregroundStyle(Theme.textPrimary)
                        Spacer(minLength: Space.s)
                        accessory
                    }
                    if let detail { Text(detail).font(.house.meta).foregroundStyle(Theme.textTertiary).paragraph() }
                }
                VStack(alignment: .leading, spacing: Space.s) { content }
            }
            .padding(Space.xl)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

extension SettingsCard where Accessory == EmptyView {
    public init(title: String, detail: String? = nil, mark: String? = nil, @ViewBuilder content: () -> Content) {
        self.init(title: title, detail: detail, mark: mark, accessory: { EmptyView() }, content: content)
    }
}

/// A step of a card: its name and where it lives on the left, then a badge column and a button column of fixed
/// widths, so every row of the card ends in the same two edges.
public struct StatusRow<Action: View>: View {
    public let title: String
    public let detail: String
    public let status: String
    public let color: Color
    @ViewBuilder public let action: Action

    public init(title: String, detail: String, status: String, color: Color, @ViewBuilder action: () -> Action) {
        self.title = title
        self.detail = detail
        self.status = status
        self.color = color
        self.action = action()
    }

    public var body: some View {
        HStack(spacing: Space.l) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(title).font(.house.body.weight(.medium)).foregroundStyle(Theme.textPrimary).lineLimit(1)
                Text(detail).font(.house.meta).foregroundStyle(Theme.textTertiary)
                    .lineLimit(1).truncationMode(.middle).help(detail)
            }
            Spacer(minLength: Space.s)
            Chip(text: status, color: color)
                .frame(width: SettingsMetrics.statusWidth, alignment: .leading)
            action.frame(width: SettingsMetrics.actionWidth, alignment: .trailing)
        }
        .frame(minHeight: SettingsMetrics.rowHeight)
        .accessibilityElement(children: .contain)
    }
}

/// The fields of a server entry as mono key and value lines in a recessed well; values are selectable.
public struct EntryLines: View {
    public struct Field {
        public let key: String
        public let value: String

        public init(key: String, value: String) {
            self.key = key
            self.value = value
        }
    }

    public let fields: [Field]

    public init(fields: [Field]) {
        self.fields = fields
    }

    public var body: some View {
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Space.l, verticalSpacing: Space.xxs) {
            ForEach(fields, id: \.key) { field in
                GridRow {
                    Text(field.key).font(.house.mono).foregroundStyle(Theme.textTertiary)
                    Text(field.value).font(.house.mono).foregroundStyle(Theme.textSecondary)
                        .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                }
            }
        }
        .padding(.horizontal, Space.m).padding(.vertical, Space.s)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.wash.opacity(Theme.opacity.faint), in: RoundedRectangle(cornerRadius: Radius.tile, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

/// A choice among a few values, the chosen one lit. Control height.
public struct SegmentChip: View {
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
            Text(title)
                .font(.house.control).monospacedDigit()
                .foregroundStyle(selected ? Theme.canvas : Theme.textSecondary)
                .padding(.horizontal, Space.l)
                .frame(height: Size.control)
                .background {
                    if selected { Capsule().fill(Theme.brand) } else { Capsule().fill(Theme.wash.opacity(Theme.opacity.wash)) }
                }
                .overlay(Capsule().strokeBorder(Theme.hairline, lineWidth: 0.5))
                .contentShape(Capsule())
        }
        .buttonStyle(PressStyle(hit: AnyShape(Capsule()), lift: 0.08))
    }
}

/// An on/off setting: the label on the left, the switch on the right, and the whole row is the button.
public struct SwitchRow: View {
    public let title: String
    public var detail: String?
    @Binding var isOn: Bool

    public init(title: String, detail: String? = nil, isOn: Binding<Bool>) {
        self.title = title
        self.detail = detail
        self._isOn = isOn
    }

    public var body: some View {
        Button { withAnimation(Motion.snappy) { isOn.toggle() } } label: {
            HStack(spacing: Space.l) {
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(title).font(.house.body.weight(.medium)).foregroundStyle(Theme.textPrimary).lineLimit(1)
                    if let detail { Text(detail).font(.house.meta).foregroundStyle(Theme.textTertiary) }
                }
                Spacer(minLength: Space.l)
                SwitchTrack(isOn: isOn)
            }
            .padding(.horizontal, SettingsMetrics.rowInset)
            .frame(minHeight: SettingsMetrics.rowHeight)
        }
        .buttonStyle(RowPressStyle())
        .padding(.horizontal, -SettingsMetrics.rowInset)
        .accessibilityLabel(title)
        .accessibilityValue(isOn ? "On" : "Off")
        .accessibilityAddTraits(.isToggle)
    }
}

private struct SwitchTrack: View {
    public let isOn: Bool

    public var body: some View {
        Capsule().fill(isOn ? Theme.accent : Theme.wash.opacity(0.18))
            .frame(width: 34, height: 20)
            .overlay(Capsule().strokeBorder(Theme.hairline, lineWidth: 0.5))
            .overlay(alignment: isOn ? .trailing : .leading) {
                Circle().fill(isOn ? Theme.canvas : Theme.textSecondary).frame(width: 14, height: 14).padding(3)
            }
    }
}

public struct ProblemText: View {
    public let text: String

    public init(text: String) {
        self.text = text
    }

    public var body: some View {
        HStack(alignment: .top, spacing: Space.s) {
            Image(systemName: "exclamationmark.circle").font(.system(size: 11, weight: .medium))
            Text(text).font(.house.meta).fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(Theme.crit)
        .transition(.opacity.combined(with: .move(edge: .top)))
    }
}

/// A step's result line: the outcome in its signal colour; the fix hint below it in the secondary colour.
public struct StatusLine: View {
    public let text: String
    public var signal: Signal?
    public var hint: String?

    public init(text: String, signal: Signal? = nil, hint: String? = nil) {
        self.text = text
        self.signal = signal
        self.hint = hint
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            Text(text).font(.house.control).foregroundStyle(signal.map(Theme.color(for:)) ?? Theme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            if let hint {
                Text(hint).font(.house.meta).foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            }
        }
    }
}

/// Copies a command; the glyph turns into a check for a moment so the press never looks like nothing happened.
public struct CopyButton: View {
    public let text: String
    public let help: String
    @State private var copied = false
    /// The pending reset, cancelled by a new press so the check always stays the full time.
    @State private var reset: Task<Void, Never>?

    public init(text: String, help: String) {
        self.text = text
        self.help = help
    }

    public var body: some View {
        IconButton(symbol: copied ? "checkmark" : "doc.on.doc", help: copied ? "Copied" : help,
                   tint: copied ? Theme.ok : Theme.textSecondary) {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            withAnimation(Motion.snappy) { copied = true }
            reset?.cancel()
            reset = Task {
                try? await Task.sleep(for: .milliseconds(1500))
                guard !Task.isCancelled else { return }
                withAnimation(Motion.snappy) { copied = false }
            }
        }
    }
}
