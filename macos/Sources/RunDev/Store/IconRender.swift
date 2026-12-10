// `RunDev --render-icon <png> <pixels> [--glyph]`: the app icon (or the menu bar glyph) drawn from code, so
// Brand/ never holds a hand-edited image. scripts/render-icons.sh turns these into AppIcon.icns.
import AppKit

@MainActor
enum IconRender {
    static func write(to path: String, pixels: Int, glyph: Bool) throws {
        let size = NSSize(width: pixels, height: pixels)
        guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
                                            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                            bytesPerRow: 0, bitsPerPixel: 0) else { throw CocoaError(.fileWriteUnknown) }
        bitmap.size = size
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        let rect = NSRect(origin: .zero, size: size)
        if glyph {
            symbol(in: rect, color: .black)
        } else {
            // The macOS icon grid: the tile inset by 10% with a continuous-looking corner of 22.5%.
            let tile = rect.insetBy(dx: size.width * 0.1, dy: size.height * 0.1)
            let shape = NSBezierPath(roundedRect: tile, xRadius: tile.width * 0.225, yRadius: tile.width * 0.225)
            NSGradient(colors: [NSColor(red: 0.27, green: 0.78, blue: 0.83, alpha: 1),
                                NSColor(red: 0.04, green: 0.49, blue: 0.58, alpha: 1)])?.draw(in: shape, angle: -90)
            symbol(in: tile.insetBy(dx: tile.width * 0.2, dy: tile.height * 0.2), color: .white)
        }
        NSGraphicsContext.restoreGraphicsState()
        guard let png = bitmap.representation(using: .png, properties: [:]) else { throw CocoaError(.fileWriteUnknown) }
        try png.write(to: URL(fileURLWithPath: path), options: .atomic)
    }

    private static func symbol(in rect: NSRect, color: NSColor) {
        let configuration = NSImage.SymbolConfiguration(pointSize: rect.height, weight: .semibold)
            .applying(.init(paletteColors: [color]))
        guard let image = NSImage(systemSymbolName: "bolt.horizontal.fill", accessibilityDescription: "Run.dev")?
            .withSymbolConfiguration(configuration) else { return }
        let fitted = image.size.width > 0 ? min(rect.width / image.size.width, rect.height / image.size.height) : 1
        let drawn = NSSize(width: image.size.width * fitted, height: image.size.height * fitted)
        image.draw(in: NSRect(x: rect.midX - drawn.width / 2, y: rect.midY - drawn.height / 2, width: drawn.width, height: drawn.height))
    }
}
