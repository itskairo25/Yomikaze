import Foundation
import Observation

// the updates feed: new chapters of the series in the library. the library is checked every few
// hours while the app is open, or when asked, one series at a time so the site isn't flooded.
// weebcentral chapter ids are ulids, they sort by when the chapter was added, so a series only
// needs the newest id seen so far to tell which chapters are new. the windows app works the same.
struct FeedEntry: Codable, Identifiable, Hashable {
    var mangaID: String
    var title: String
    var chapter: Chapter
    // when the app noticed it
    var foundAt: Date

    var id: String { chapter.id }

    // when the chapter came out, or when the app noticed it if the site gave no date
    var when: Date {
        chapter.date ?? foundAt
    }
}

@MainActor
@Observable
final class FeedStore {
    static let shared = FeedStore()

    // how often the library is checked by itself
    static let interval: TimeInterval = 6 * 60 * 60
    private static let maxEntries = 400
    private static let pause: Duration = .milliseconds(700)

    private struct Saved: Codable {
        var entries: [FeedEntry] = []
        // newest chapter id seen for each series
        var known: [String: String] = [:]
        // entries found after this were not looked at yet
        var seenAt: Date = .distantPast
        var checkedAt: Date?
    }

    private var saved = Saved()
    private(set) var isChecking = false
    private(set) var done = 0
    private(set) var total = 0

    private static var file: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent("feed.json")
    }

    private init() {
        if let data = try? Data(contentsOf: Self.file),
           let decoded = try? JSONDecoder().decode(Saved.self, from: data) {
            saved = decoded
        }
    }

    private func save() {
        guard let data = try? JSONEncoder().encode(saved) else { return }
        try? data.write(to: Self.file, options: .atomic)
    }

    var entries: [FeedEntry] {
        saved.entries
    }

    var seenAt: Date {
        saved.seenAt
    }

    var checkedAt: Date? {
        saved.checkedAt
    }

    // new chapters the user hasn't looked at yet
    var unseen: Int {
        saved.entries.filter { $0.foundAt > saved.seenAt }.count
    }

    func markSeen() {
        guard unseen > 0 else { return }
        saved.seenAt = Date()
        save()
    }

    func clear() {
        saved.entries.removeAll()
        save()
    }

    // at launch and back from the background, when the last check is a while ago
    func checkIfDue(series: [(id: String, title: String)]) async {
        if let last = saved.checkedAt, Date().timeIntervalSince(last) < Self.interval {
            return
        }
        await check(series: series)
    }

    // imported series are skipped, they only change by importing
    func check(series: [(id: String, title: String)]) async {
        guard !isChecking, !OfflineMode.isForced, NetworkMonitor.shared.isOnline else { return }
        let list = series.filter { WeebCentral.hasUpdates($0.id) }
        guard !list.isEmpty else { return }
        isChecking = true
        done = 0
        total = list.count
        AppLog.info("checking \(list.count) series for new chapters")
        var found = 0
        var failed = 0
        for (index, item) in list.enumerated() {
            if index > 0 {
                try? await Task.sleep(for: Self.pause)
            }
            if Task.isCancelled {
                break
            }
            do {
                let chapters = try await WeebCentral.shared.chapters(mangaID: item.id)
                if !chapters.isEmpty {
                    found += merge(mangaID: item.id, title: item.title, list: chapters)
                    DiskCache.save(chapters, name: DiskCache.chaptersName(item.id))
                }
            } catch {
                failed += 1
            }
            done = index + 1
        }
        saved.checkedAt = Date()
        save()
        isChecking = false
        AppLog.info("update check done: \(found) new chapters, \(failed) series failed")
    }

    // records the chapters newer than the newest one seen before. the first look at a series
    // only remembers where it is, the chapters already out aren't news.
    private func merge(mangaID: String, title: String, list: [Chapter]) -> Int {
        if SourceManager.isSource(mangaID) {
            return mergeInOrder(mangaID: mangaID, title: title, list: list)
        }
        guard let newest = list.map(\.id).max() else { return 0 }
        guard let known = saved.known[mangaID] else {
            saved.known[mangaID] = newest
            return 0
        }
        // oldest first, so the newest ends up on top
        let fresh = list.filter { $0.id > known }.sorted { $0.id < $1.id }
        let now = Date()
        for chapter in fresh where !saved.entries.contains(where: { $0.chapter.id == chapter.id }) {
            saved.entries.insert(FeedEntry(mangaID: mangaID, title: title, chapter: chapter, foundAt: now), at: 0)
        }
        if saved.entries.count > Self.maxEntries {
            saved.entries.removeLast(saved.entries.count - Self.maxEntries)
        }
        if newest > known {
            saved.known[mangaID] = newest
        }
        return fresh.count
    }

    // chapter ids of sources don't sort by date, their list is newest first instead:
    // what comes before the newest one seen last time is new
    private func mergeInOrder(mangaID: String, title: String, list: [Chapter]) -> Int {
        guard let newest = list.first?.id else { return 0 }
        guard let known = saved.known[mangaID], let seenAt = list.firstIndex(where: { $0.id == known }) else {
            saved.known[mangaID] = newest
            return 0
        }
        let now = Date()
        let fresh = list.prefix(seenAt)
        for chapter in fresh.reversed() where !saved.entries.contains(where: { $0.chapter.id == chapter.id }) {
            saved.entries.insert(FeedEntry(mangaID: mangaID, title: title, chapter: chapter, foundAt: now), at: 0)
        }
        if saved.entries.count > Self.maxEntries {
            saved.entries.removeLast(saved.entries.count - Self.maxEntries)
        }
        saved.known[mangaID] = newest
        return fresh.count
    }
}
