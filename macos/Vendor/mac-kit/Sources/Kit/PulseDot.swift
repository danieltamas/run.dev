import AppKit
import SwiftUI

/// A live-state dot. The pulse is a Core Animation layer, so it costs the SwiftUI layout nothing (docs/DESIGN.md).
/// It pulses only while its panel is visible and motion is allowed, and its layers are built once: a redraw with the
/// same colour and state changes nothing, so a list of dots costs no Core Animation work per update.
public struct PulseDot: View {
    public var color: Color = Theme.ok
    public var live = true
    @Environment(\.stillImage) private var still
    @Environment(\.panelVisible) private var panelVisible
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(color: Color = Theme.ok, live: Bool = true) {
        self.color = color
        self.live = live
    }

    public var body: some View {
        PulseLayer(color: NSColor(color), live: live && !still && panelVisible && !reduceMotion)
            .frame(width: 10, height: 10)
    }
}

private struct PulseLayer: NSViewRepresentable {
    let color: NSColor
    let live: Bool

    final class Coordinator {
        let dot = CALayer()
        let ring = CALayer()
        var color: NSColor?
        var live: Bool?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        view.wantsLayer = true
        let parts = context.coordinator
        parts.dot.frame = CGRect(x: 2, y: 2, width: 6, height: 6)
        parts.dot.cornerRadius = 3
        parts.ring.frame = CGRect(x: 0, y: 0, width: 10, height: 10)
        parts.ring.cornerRadius = 5
        parts.ring.borderWidth = 1
        view.layer?.addSublayer(parts.ring)
        view.layer?.addSublayer(parts.dot)
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        let parts = context.coordinator
        if parts.color != color {
            parts.color = color
            parts.dot.backgroundColor = color.cgColor
            parts.ring.borderColor = color.cgColor
        }
        guard parts.live != live else { return }
        parts.live = live
        parts.ring.isHidden = !live
        guard live else {
            parts.ring.removeAnimation(forKey: "pulse")
            return
        }
        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 0.6; scale.toValue = 1.5
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0.8; fade.toValue = 0
        let group = CAAnimationGroup()
        group.animations = [scale, fade]
        group.duration = 1.6
        group.repeatCount = .infinity
        parts.ring.add(group, forKey: "pulse")
    }
}
