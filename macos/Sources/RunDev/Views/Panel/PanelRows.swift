import MacKit
import SwiftUI

/// A domain: the address (opens in the browser), the service behind it, its status.
struct DomainRow: View {
    let store: AppStore
    let service: ServiceItem

    var body: some View {
        HStack(spacing: Space.s) {
            PulseDot(color: Format.color(service.status), live: service.isUp)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(service.domain).font(.house.rowTitle).foregroundStyle(Theme.textPrimary).lineLimit(1).truncationMode(.middle)
                    .probeText("domain", service.domain, row: "domain:\(service.domain)")
                Text("\(service.id) on :\(service.port)").font(.house.meta).foregroundStyle(Theme.textTertiary).lineLimit(1)
                    .probeText("domain-service", service.id, row: "domain:\(service.domain)")
            }
            Spacer(minLength: Space.xs)
            IconButton(symbol: "safari", help: "Open in the browser") { store.openDomain(service.domain) }
                .probe("open", row: "domain:\(service.domain)")
        }
    }
}

/// A run of log lines from one source: the source and the time of its last line once, then each line, stderr in red,
/// URLs clickable.
struct LogGroupRow: View {
    let group: LogGroup

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            HStack(spacing: Space.s) {
                Text(group.title).font(.house.badge).foregroundStyle(Theme.textSecondary).lineLimit(1).truncationMode(.middle)
                    .probeText("log-source", group.source, row: "log:\(group.id)")
                Spacer(minLength: Space.xs)
                Text(Format.time(group.lines.last?.tsMs ?? 0)).font(.house.badge).monospacedDigit().foregroundStyle(Theme.textTertiary)
            }
            ForEach(group.lines) { line in
                Text(Self.linked(line.text)).font(.house.mono)
                    .foregroundStyle(line.stream == "stderr" ? Theme.crit : Theme.textPrimary)
                    .lineLimit(Size.clampLines)
                    .textSelection(.enabled)
                    .probeText("log-text", line.text, row: "log:\(line.id)")
            }
        }
        .padding(.vertical, Space.xs)
        // Without this the row is as wide as its text and the stack centres it, so lines zigzag.
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The line with every http(s) URL as a link; the rest stays plain text.
    static func linked(_ text: String) -> AttributedString {
        var result = AttributedString(text)
        for match in text.matches(of: /https?:\/\/[^\s'"<>)\]]+/) {
            guard let url = URL(string: String(match.output)),
                  let lower = AttributedString.Index(match.range.lowerBound, within: result),
                  let upper = AttributedString.Index(match.range.upperBound, within: result) else { continue }
            result[lower..<upper].link = url
            result[lower..<upper].foregroundColor = Theme.accent
        }
        return result
    }
}

/// Star on GitHub, Restart and Quit: one row, nothing that only takes room.
struct PanelFooter: View {
    let store: AppStore

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            RowDivider()
            HStack(spacing: Space.s) {
                if !store.starred {
                    StarOffer(starring: store.starring, help: "Star \(AboutModel.repo) on GitHub with your gh account") { store.star() }
                }
                Spacer(minLength: Space.xs)
                AppControls(restart: { AppLifecycle.restart() }, quit: { AppLifecycle.quit() })
            }
        }
    }
}
