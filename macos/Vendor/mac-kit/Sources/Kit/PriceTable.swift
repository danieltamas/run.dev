import SwiftUI

/// One line of the price table: the model, a second line of facts, and the price cells already formatted.
public struct PriceTableRow: Identifiable, Equatable {
    public let id: String
    public let vendor: String
    public let detail: String
    /// One formatted cell per column; empty when the model has no price.
    public let prices: [String]
    public var editable = false

    public init(id: String, vendor: String, detail: String, prices: [String], editable: Bool = false) {
        self.id = id
        self.vendor = vendor
        self.detail = detail
        self.prices = prices
        self.editable = editable
    }
}

/// A scrolling table of models and their prices: vendor mark and the whole id (it wraps, never cut) on the left, fixed
/// price columns on the right, the header held still above the rows. Only an `editable` row can be pressed.
public struct PriceTable: View {
    public let columns: [String]
    public let rows: [PriceTableRow]
    public var empty = "Nothing matches"
    public let edit: (String) -> Void

    public init(columns: [String], rows: [PriceTableRow], empty: String = "Nothing matches", edit: @escaping (String) -> Void) {
        self.columns = columns
        self.rows = rows
        self.empty = empty
        self.edit = edit
    }

    private static let cell: CGFloat = 56

    public var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .bottom, spacing: Space.s) {
                Eyebrow(text: "Model").frame(maxWidth: .infinity, alignment: .leading)
                ForEach(columns, id: \.self) { title in
                    Eyebrow(text: title).multilineTextAlignment(.trailing).fixedSize(horizontal: false, vertical: true)
                        .frame(width: Self.cell, alignment: .trailing)
                }
            }
            .padding(.vertical, Space.s)
            RowDivider()
            if rows.isEmpty {
                Text(empty).font(.house.meta).foregroundStyle(Theme.textTertiary).padding(.vertical, Space.xl)
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(rows) { row in
                            line(row)
                            RowDivider()
                        }
                    }
                }
                .frame(height: Size.priceTable)
            }
        }
    }

    @ViewBuilder private func line(_ row: PriceTableRow) -> some View {
        if row.editable {
            Button { edit(row.id) } label: { content(row).padding(.horizontal, Space.m) }
                .buttonStyle(RowPressStyle())
                .padding(.horizontal, -Space.m)
                .accessibilityLabel("Edit \(row.id)")
        } else {
            content(row)
        }
    }

    private func content(_ row: PriceTableRow) -> some View {
        HStack(alignment: .top, spacing: Space.s) {
            HStack(alignment: .top, spacing: Space.m) {
                VendorMark(vendor: row.vendor).padding(.top, Space.xxs)
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(row.id).font(.house.mono).foregroundStyle(Theme.textPrimary).detailLines()
                    Text(row.detail).font(.house.meta).foregroundStyle(Theme.textTertiary).detailLines()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if row.prices.isEmpty {
                Text("no price").font(.house.meta).foregroundStyle(Theme.textTertiary)
                    .frame(width: Self.cell * CGFloat(columns.count) + Space.s * CGFloat(columns.count - 1), alignment: .trailing)
                    .padding(.top, Space.xxs)
            } else {
                ForEach(Array(row.prices.enumerated()), id: \.offset) { _, price in
                    Text(price).font(.house.mono).foregroundStyle(price == PriceTable.blank ? Theme.textTertiary : Theme.textPrimary)
                        .lineLimit(1).minimumScaleFactor(0.8)
                        .frame(width: Self.cell, alignment: .trailing)
                        .padding(.top, Space.xxs)
                }
            }
        }
        .padding(.vertical, Space.m)
    }

    /// The cell of a price the list does not have (a cache price, usually): a dash, never a guess.
    public static let blank = "-"
}
