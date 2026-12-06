import Foundation
#if canImport(UIKit)
import UIKit
#endif

// a small log file for bug reports: errors and notable events, never page contents or logins.
// kept in Application Support/Logs, the oldest half is dropped once it grows past a megabyte.
enum AppLog {
    private static let maxBytes = 1_000_000
    private static let lock = NSLock()

    static var folder: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let folder = support.appendingPathComponent("Logs", isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    private static var file: URL {
        folder.appendingPathComponent("yomikaze.log")
    }

    private static let timeFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd HH:mm:ss"
        return formatter
    }()

    static func info(_ message: String) {
        write("INFO", message)
    }

    static func warn(_ message: String) {
        write("WARN", message)
    }

    static func error(_ message: String) {
        write("ERROR", message)
    }

    private static func write(_ level: String, _ message: String) {
        lock.lock()
        defer { lock.unlock() }
        let url = file
        let manager = FileManager.default
        if let size = (try? manager.attributesOfItem(atPath: url.path))?[.size] as? Int, size > maxBytes,
           let text = try? String(contentsOf: url, encoding: .utf8) {
            // keep the newer half
            let half = text.index(text.startIndex, offsetBy: text.count / 2)
            let rest = text[half...]
            let start = rest.firstIndex(of: "\n").map { rest.index(after: $0) } ?? half
            try? String(text[start...]).write(to: url, atomically: true, encoding: .utf8)
        }
        let padded = level.padding(toLength: 5, withPad: " ", startingAt: 0)
        let line = "\(timeFormatter.string(from: Date())) \(padded) \(message.replacingOccurrences(of: "\n", with: " "))\n"
        let data = Data(line.utf8)
        if let handle = try? FileHandle(forWritingTo: url) {
            handle.seekToEndOfFile()
            handle.write(data)
            try? handle.close()
        } else {
            try? data.write(to: url, options: .atomic)
        }
    }

    static var size: Int64 {
        let attributes = try? FileManager.default.attributesOfItem(atPath: file.path)
        return (attributes?[.size] as? NSNumber)?.int64Value ?? 0
    }

    static func clear() {
        lock.lock()
        defer { lock.unlock() }
        try? FileManager.default.removeItem(at: file)
    }

    // the log with a short header about this device, written to a file ready to share
    @MainActor
    static func exportFile() -> URL? {
        lock.lock()
        let log = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
        lock.unlock()
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        #if canImport(UIKit)
        let device = "\(UIDevice.current.model), \(UIDevice.current.systemName) \(UIDevice.current.systemVersion)"
        #else
        let device = ProcessInfo.processInfo.operatingSystemVersionString
        #endif
        let header = """
        Yomikaze \(version) (\(build)) for iOS
        Device: \(device)
        Exported: \(timeFormatter.string(from: Date()))


        """
        let text = header + (log.isEmpty ? "(the log is empty)\n" : log)
        let stamp = timeFormatter.string(from: Date())
            .replacingOccurrences(of: ":", with: "-")
            .replacingOccurrences(of: " ", with: "_")
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("Yomikaze-log-\(stamp).txt")
        do {
            try text.write(to: url, atomically: true, encoding: .utf8)
            return url
        } catch {
            return nil
        }
    }
}
