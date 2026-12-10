// Layout probes for the render manifest (docs/PROTOCOL.md "App renders"): each tagged control and text
// reports its frame in the render's coordinate space. Outside a render the probes cost one preference.
import AppKit
import SwiftUI

struct ProbeRecord: Equatable {
    enum Kind: Equatable { case control(role: String, binding: String?), text(value: String) }
    var id: String
    var row: String?
    var kind: Kind
    var frame: CGRect
}

struct ProbeKey: PreferenceKey {
    static let defaultValue: [ProbeRecord] = []
    static func reduce(value: inout [ProbeRecord], nextValue: () -> [ProbeRecord]) { value += nextValue() }
}

enum ProbeSpace {
    static let name = "rundev-render"
}

private struct ProbeReader: View {
    let record: (CGRect) -> ProbeRecord
    var body: some View {
        GeometryReader { geometry in
            Color.clear.preference(key: ProbeKey.self, value: [record(geometry.frame(in: .named(ProbeSpace.name)))])
        }
    }
}

extension View {
    /// Tags a control: `id` is what a replay presses, `row` the row it sits in, `binding` the YAML key it edits.
    func probe(_ id: String, row: String? = nil, role: String = "button", binding: String? = nil) -> some View {
        background(ProbeReader { ProbeRecord(id: id, row: row, kind: .control(role: role, binding: binding), frame: $0) })
    }

    /// Tags a displayed string so the manifest can say whether it was cut short.
    func probeText(_ id: String, _ value: String, row: String? = nil) -> some View {
        background(ProbeReader { ProbeRecord(id: id, row: row, kind: .text(value: value), frame: $0) })
    }
}

extension ProbeRecord {
    /// A text is truncated when its one-line natural width exceeds the width it was given.
    func manifest(fontSize: CGFloat = 13) -> [String: Any] {
        var entry: [String: Any] = ["id": id]
        if let row { entry["row"] = row }
        switch kind {
        case let .control(role, binding):
            entry["role"] = role
            if let binding { entry["binding"] = binding }
            entry["frame"] = ["x": Double(frame.minX), "y": Double(frame.minY), "w": Double(frame.width), "h": Double(frame.height)]
        case let .text(value):
            let natural = (value as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: fontSize)]).width
            entry["value"] = value
            entry["truncated"] = natural > frame.width + 1
        }
        return entry
    }
}
