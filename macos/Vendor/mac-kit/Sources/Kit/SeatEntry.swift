import SwiftUI

/// One seat in a Settings list: its vendor mark, name, the whole model id (it wraps, never cut), the meta line,
/// the last preflight in plain words, and a control on the right. `marked` is the seat the panel opened.
public struct SeatEntry<Control: View>: View {
    public let vendor: String
    public let name: String
    public let model: String
    public let meta: String
    public var status: String?
    public var statusOK = false
    public var detail = ""
    public var marked = false
    @ViewBuilder public let control: Control

    public init(vendor: String, name: String, model: String, meta: String, status: String? = nil, statusOK: Bool = false, detail: String = "", marked: Bool = false, @ViewBuilder control: () -> Control) {
        self.vendor = vendor
        self.name = name
        self.model = model
        self.meta = meta
        self.status = status
        self.statusOK = statusOK
        self.detail = detail
        self.marked = marked
        self.control = control()
    }

    public var body: some View {
        HStack(alignment: .top, spacing: Space.l) {
            VendorMark(vendor: vendor, color: marked ? Theme.accent : Theme.textSecondary).padding(.top, Space.xxs)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(name).font(.house.body.weight(.medium)).foregroundStyle(marked ? Theme.accent : Theme.textPrimary).lineLimit(1)
                Text(model).font(.house.mono).foregroundStyle(Theme.textSecondary).detailLines()
                Text(meta).font(.house.meta).foregroundStyle(Theme.textTertiary).detailLines()
                if let status {
                    Text(status).font(.house.meta).foregroundStyle(statusOK ? Theme.ok : Theme.crit).detailLines()
                    if !detail.isEmpty { Text(detail).font(.house.meta).foregroundStyle(Theme.textTertiary).detailLines() }
                }
            }
            Spacer(minLength: Space.l)
            control
        }
        .padding(.vertical, Space.m)
        .frame(minHeight: SettingsMetrics.rowHeight)
        .background(Theme.accent.opacity(marked ? Theme.opacity.faint : 0))
    }
}
