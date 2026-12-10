import AppKit
import SwiftUI

/// Every number and size a view may use. Views name a token, never a literal (docs/DESIGN.md "Tokens").
public struct HouseFont: Sendable {
    public let eyebrow = Font.system(size: 9.5, weight: .semibold)
    public let badge = Font.system(size: 10.5, weight: .semibold).monospacedDigit()
    public let meta = Font.system(size: 11)
    public let control = Font.system(size: 12, weight: .semibold)
    public let body = Font.system(size: 12.5)
    public let rowTitle = Font.system(size: 13, weight: .medium)
    public let header = Font.system(size: 15, weight: .semibold)
    public let sectionTitle = Font.system(size: 18, weight: .semibold)
    public let modalTitle = Font.system(size: 20, weight: .semibold)
    public let paneTitle = Font.system(size: 24, weight: .semibold)
    public let statSmall = Font.system(size: 17, weight: .semibold, design: .rounded)
    public let statValue = Font.system(size: 26, weight: .semibold, design: .rounded)
    public let mono = Font.system(size: 11.5, design: .monospaced)
    public let metaStrong = Font.system(size: 11, weight: .semibold)
}

extension Font {
    public static let house = HouseFont()
}

public enum Radius {
    public static let bezel: CGFloat = 3
    public static let tile: CGFloat = 7
    public static let row: CGFloat = 8
    public static let control: CGFloat = 10
    public static let smallCard: CGFloat = 14
    public static let card: CGFloat = 16
}

public enum Space {
    public static let xxs: CGFloat = 2
    public static let xs: CGFloat = 4
    public static let s: CGFloat = 6
    public static let m: CGFloat = 8
    public static let l: CGFloat = 12
    public static let xl: CGFloat = 16
    public static let xxl: CGFloat = 22
    /// A button floating inside the bottom-trailing corner of a field.
    public static let float: CGFloat = 10
    public static let pane: CGFloat = 28
    /// Panel horizontal inset; the footer uses the same value.
    public static let panelInset: CGFloat = 14
}

public enum Size {
    /// Every interactive control that sits in a row: one height, fixed, measured by a test.
    public static let control: CGFloat = 28
    public static let iconButton: CGFloat = 28
    public static let chip: CGFloat = 20
    public static let tabIsland: CGFloat = 34
    /// The name column of a detail screen's facts, wide enough for "Response time".
    public static let detailLabel: CGFloat = 96
    public static let settingsRow: CGFloat = 34
    public static let menuBarGlyph: CGFloat = 18
    /// A long claim detail (a fix) shows this many lines and opens on demand; one under `clampChars` characters never clamps.
    public static let clampLines = 3
    public static let clampChars = 170
    /// A long answer shows this many characters before "Show the full text".
    public static let longTextChars = 3000
    /// A fenced code block in an answer shows this many lines, and at most `codePreviewChars` characters (long lines
    /// wrap), before "Show all lines", so a pasted script does not bury the prose around it.
    public static let codePreviewLines = 8
    public static let codePreviewChars = 600
    /// What a long text shows, as plain prose, while its Markdown is still being parsed.
    public static let placeholderChars = 400
    public static let panelWidth: CGFloat = 404
    public static let panelMaxHeight: CGFloat = 780
    /// The open panel is this tall in every tab, like its sibling apps: the tallest that fits the screen, at most `panelMaxHeight`.
    public static var panelHeight: CGFloat { min(panelMaxHeight, (NSScreen.main?.visibleFrame.height ?? 820) - 40) }
    public static let settingsMin = CGSize(width: 760, height: 540)
    /// The first-run Setup window: fixed, wide enough for three seat tiles a row, tall enough for seven tiles.
    public static let setupWindow = CGSize(width: 760, height: 560)
    /// The least width of one tile in Setup's grids: three a row in the window.
    public static let setupTile: CGFloat = 210
    /// The left column of Setup's council and routes steps, the tiles that are dragged.
    public static let setupColumn: CGFloat = 250
    public static let settingsSidebar: CGFloat = 196
    public static let modalWidth: CGFloat = 520
    public static let panelListLimit: CGFloat = 340
    /// Room kept under a scrolling list so the last row clears a floating action.
    public static let floatingClearance: CGFloat = 64
    public static let bentoSide: CGFloat = 140
    public static let bentoRing: CGFloat = 96
    public static let sidebarGlyph: CGFloat = 24
    /// A vendor's mark beside a seat name.
    public static let vendorMark: CGFloat = 16
    /// The icon on a More apps card, and the one beside the About version line.
    public static let paragraph: CGFloat = 360
    /// The wrapping text of a row that shares its line with a state chip and a button.
    public static let rowText: CGFloat = 240
    /// The scrolling model table in Settings: tall enough to read a screenful, short enough to leave the card above it in view.
    public static let priceTable: CGFloat = 380
    /// The Costs pane: the day bars' strip, the least a bar shows, and the share meter.
    public static let barStrip: CGFloat = 72
    /// The follow-up box: half the height an open editor takes, and the tile of one attachment.
    public static let followUpEditor: CGFloat = 112
    public static let attachment: CGFloat = 44
    public static let barMin: CGFloat = 3
    public static let shareBar: CGFloat = 4
    public static let shareBarMin: CGFloat = 2
    public static let appIcon: CGFloat = 52
    public static let aboutIcon: CGFloat = 64
}

/// Named opacities; literal opacities live only in `Kit/`.
public struct HouseOpacity {
    public let faint = 0.04
    public let wash = 0.07
    public let tint = 0.14
    public let lift = 0.16
    public let ring = 0.5
    public let dim = 0.58
}

/// Springs only: nothing snaps or eases linearly.
public enum Motion {
    public static let spring = Animation.spring(response: 0.42, dampingFraction: 0.82)
    public static let snappy = Animation.spring(response: 0.28, dampingFraction: 0.86)
    public static let gentle = Animation.spring(response: 0.7, dampingFraction: 0.9)
    /// `RiseIn` delay per index, capped at index 10.
    public static let riseDelay = 0.035
    public static let riseIndexCap = 10
}

extension Color {
    public init(hex: UInt32, opacity: Double = 1) {
        self.init(.sRGB, red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255, opacity: opacity)
    }
}

extension View {
    /// Detail text wraps to every line it needs: a reason is never cut short.
    public func detailLines() -> some View { fixedSize(horizontal: false, vertical: true) }

    /// A paragraph that wraps at `Size.paragraph` when nothing offers it a width, so a long text never sets the
    /// natural width of a pane; given a width it wraps at that width.
    public func paragraph(ideal: CGFloat = Size.paragraph) -> some View {
        frame(idealWidth: ideal, maxWidth: .infinity, alignment: .leading).fixedSize(horizontal: false, vertical: true)
    }
}
