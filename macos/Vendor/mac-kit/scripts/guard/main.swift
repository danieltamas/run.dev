// The guard command an app runs on its own source folder: every rule in GuardScanner, one line per
// violation as `guard: <file>:<line>: <rule>`, then the reason indented on the next line.
// Exit 0 when clean, 1 on any violation, 2 on a usage or read error.
import Foundation

let arguments = CommandLine.arguments
guard arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: guard.sh <source folder>\n".utf8))
    exit(2)
}

do {
    let files = try GuardScanner.files(in: URL(fileURLWithPath: arguments[1]))
    // "Exactly one inFlight.perform" is a fact about the kit, so it holds only where the scanned tree
    // contains the kit's AsyncPress. An app folder without the kit has no press site of its own.
    let scansKitPress = files.contains {
        $0.pathComponents.contains("Kit")
            && $0.lastPathComponent.replacingOccurrences(of: ".txt", with: "") == "AsyncPress.swift"
    }
    var count = 0
    for rule in GuardScanner.Rule.allCases {
        var violations = try GuardScanner.violations(guard: rule, in: files)
        if rule == .press && !scansKitPress {
            violations.removeAll { $0.rule.hasPrefix("Press: expected exactly one") }
        }
        for violation in violations {
            print("guard: \(violation.file):\(max(violation.line, 1)): \(rule.rawValue)")
            print("  \(violation.rule)")
        }
        count += violations.count
    }
    exit(count == 0 ? 0 : 1)
} catch {
    FileHandle.standardError.write(Data("guard: cannot read \(arguments[1]): \(error)\n".utf8))
    exit(2)
}
