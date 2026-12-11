import Foundation

/// "X.Y.Z" or "vX.Y.Z" as three numbers; anything else is nil, so no claim is made about it (from Agencil).
enum SemanticVersion {
    static func parse(_ text: String?) -> [Int]? {
        guard var text = text?.trimmingCharacters(in: .whitespacesAndNewlines) else { return nil }
        if text.hasPrefix("v") { text.removeFirst() }
        let parts = text.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 3 else { return nil }
        var numbers: [Int] = []
        for part in parts {
            guard !part.isEmpty, part.count <= 9, part.allSatisfy({ $0.isASCII && $0.isNumber }), let number = Int(part) else { return nil }
            numbers.append(number)
        }
        return numbers
    }

    static func text(_ numbers: [Int]) -> String { numbers.map(String.init).joined(separator: ".") }
}

/// An installed app against the latest release (from Agencil, Settings > More apps).
public enum InstalledStanding: Sendable, Equatable {
    case notInstalled
    case current
    /// The installed copy is older; latest is the release's version as X.Y.Z.
    case behind(latest: String)
    case ahead
    /// Installed, but its version or the latest tag is missing or not X.Y.Z: no claim either way.
    case unknown

    public static func compare(isInstalled: Bool, installedVersion: String?, latestTag: String?) -> InstalledStanding {
        guard isInstalled else { return .notInstalled }
        guard let installed = SemanticVersion.parse(installedVersion), let latest = SemanticVersion.parse(latestTag) else { return .unknown }
        if installed.lexicographicallyPrecedes(latest) { return .behind(latest: SemanticVersion.text(latest)) }
        if latest.lexicographicallyPrecedes(installed) { return .ahead }
        return .current
    }
}
