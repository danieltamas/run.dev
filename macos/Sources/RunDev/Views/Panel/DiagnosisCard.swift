import MacKit
import SwiftUI

/// Claude's answer about a service, above the tabs: "Diagnosing..." while it is asked, then the answer
/// (selectable, inline markdown) or why there is none. Closed with its x.
struct DiagnosisCard: View {
    let diagnosis: Diagnosis
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.s) {
                Image(systemName: "stethoscope").foregroundStyle(Theme.accent)
                Text("Diagnose \(diagnosis.service)").font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1)
                Spacer(minLength: Space.xs)
                IconButton(symbol: "xmark", help: "Close") { close() }
            }
            switch diagnosis.outcome {
            case nil:
                OperationProgress(text: "Asking Claude about its recent output...")
            case .answer(let text)?:
                ScrollView {
                    Text(Self.markdown(text)).font(.house.body).foregroundStyle(Theme.textSecondary)
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 220)
            case .failed(let reason)?:
                Text(reason).font(.house.meta).foregroundStyle(Theme.warn).paragraph()
            }
        }
        .padding(Space.m)
        .background(Theme.wash.opacity(0.05), in: RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).strokeBorder(Theme.hairline, lineWidth: 0.5))
    }

    /// Bold, code and links from the answer; anything else stays as written.
    static func markdown(_ text: String) -> AttributedString {
        (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(text)
    }
}

/// In the Logs tab after a service's Show logs: whose lines these are, and the x back to every service.
struct LogFocusChip: View {
    let store: AppStore

    var body: some View {
        if let focus = store.logFocus {
            HStack(spacing: Space.s) {
                Chip(text: "Logs of \(focus.replacingOccurrences(of: "service:", with: ""))", symbol: "text.alignleft", color: Theme.accent)
                Button("Show all") { store.logFocus = nil }
                    .buttonStyle(.plain).font(.house.meta).foregroundStyle(Theme.textTertiary)
                Spacer()
            }
        }
    }
}
