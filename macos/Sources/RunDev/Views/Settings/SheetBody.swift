import MacKit
import SwiftUI

/// The fields of the open sheet (new project, edit project, new service, deploy), from `SheetFields`.
struct SheetBody: View {
    let store: AppStore

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            if let banner = store.banner {
                StatusLine(text: banner, signal: .warn).probeText("sheet-banner", banner)
            }
            FittingScroll(limit: Size.panelListLimit) {
                VStack(alignment: .leading, spacing: Space.m) {
                    if let sheet = store.openSheet {
                        ForEach(SheetFields.fields(for: sheet)) { field in
                            FieldBlock(title: field.title, detail: field.detail) {
                                if field.multiline {
                                    GlassEditor(text: store.binding(field), monospaced: true)
                                } else {
                                    GlassField(placeholder: field.title, text: store.binding(field))
                                }
                            }
                            .probe(field.id, role: "field", binding: field.binding)
                        }
                        if case .deploy = sheet.kind {
                            ChipButton(title: "Add step", symbol: "plus") { store.addDeployStep() }
                                .probe("add-step")
                        }
                    }
                }
            }
        }
    }
}
