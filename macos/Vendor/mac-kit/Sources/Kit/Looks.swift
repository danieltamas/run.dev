import AppKit
import SwiftUI

/// Where the chosen look is kept. The kit knows only these two closures; the store wires them to `config.json`
/// key `look`, the single place the look lives.
public struct LookPersistence: Sendable {
    public var load: @Sendable () -> String?
    public var save: @Sendable (String) throws -> Void

    public init(load: @escaping @Sendable () -> String?, save: @escaping @Sendable (String) throws -> Void) {
        self.load = load
        self.save = save
    }

    public static let none = LookPersistence(load: { nil }, save: { _ in })
}

/// The look this Mac chose. Every view that reads a `Theme` token reads it through here, so a new choice
/// redraws them all.
@MainActor
@Observable
public final class Appearance {
    public static let shared = Appearance(persistence: .none)

    /// Set directly only for drawing that must not touch the saved choice (screenshots).
    public var look: Look {
        didSet { applyToApp() }
    }

    private var persistence: LookPersistence

    public init(persistence: LookPersistence) {
        self.persistence = persistence
        look = persistence.load().flatMap(Look.init) ?? .agencil
        applyToApp()
    }

    /// Called once at launch by the store, with the config-backed persistence.
    public func attach(_ persistence: LookPersistence) {
        self.persistence = persistence
        look = persistence.load().flatMap(Look.init) ?? .agencil
    }

    /// AppKit draws a text field's placeholder and its other controls from the window's appearance, which the
    /// menu bar panel does not take from SwiftUI's colour scheme.
    private func applyToApp() {
        NSApplication.shared.appearance = NSAppearance(named: look.palette.scheme == .light ? .aqua : .darkAqua)
    }

    /// A failed write leaves the look unchanged and is thrown to the caller.
    public func choose(_ look: Look) throws {
        try persistence.save(look.rawValue)
        self.look = look
    }
}
