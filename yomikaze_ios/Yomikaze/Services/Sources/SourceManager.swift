import CryptoKit
import Foundation
import WasmKit

// sources you add from a source list: add yomikaze's own list or the address of another one,
// pick sources from it and they're downloaded and run here.
// a source is a small webassembly program (an .aix package) that knows one website; SourceRuntime runs it.
// series and chapter ids look like ext-<source>-m<hash> / -c<hash>, what they point at is in extensions.json

struct SourceRepo: Codable, Hashable, Identifiable, Sendable {
    // the address of the list itself
    var url: String
    var name: String

    var id: String { url }
}

struct AvailableSource: Hashable, Identifiable, Sendable {
    var id: String
    var name: String
    var version: Int
    var icon: URL?
    var download: URL
    var languages: [String]
    // 0 safe, 1 some mature content, 2 adult
    var contentRating: Int
    var repo: String
    // made for an older version of the format, which can't run here
    var legacy: Bool
}

struct InstalledSource: Codable, Hashable, Identifiable, Sendable {
    var id: String
    var name: String
    var version: Int
    var languages: [String]
    var url: String
    var urls: [String] = []
    var contentRating: Int = 0
    var listings: [SourceListing] = []
    var repo: String?
    var singleLanguage = true
}

enum SourceListError: LocalizedError {
    case text(String)

    var errorDescription: String? {
        switch self {
        case .text(let text): return text
        }
    }

    static var removed: SourceListError { .text(tr("This source was removed.")) }
    static var notASource: SourceListError { .text(tr("That file isn't a source.")) }
    static var notAList: SourceListError { .text(tr("That address isn't a source list.")) }
}

enum SourceManager {
    static let prefix = "ext-"
    // posted on the main thread when sources are installed or removed
    static let changed = Notification.Name("SourceManager.changed")
    // the list yomikaze offers in settings, kept in the public yomikaze-sources repository
    static let yomikazeList = "https://raw.githubusercontent.com/itskairo25/yomikaze-sources/main/index.min.json"

    static func isSource(_ id: String) -> Bool {
        id.hasPrefix(prefix)
    }

    private static func slug(_ source: String) -> String {
        source.replacingOccurrences(of: "-", with: "_")
    }

    private static func hash(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    static func seriesID(source: String, key: String) -> String {
        "\(prefix)\(slug(source))-m\(hash(key))"
    }

    static func chapterID(source: String, manga: String, key: String) -> String {
        "\(prefix)\(slug(source))-c\(hash("\(manga)\n\(key)"))"
    }

    private static var root: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let folder = support.appendingPathComponent("Sources", isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    static func directory(for id: String) -> URL {
        root.appendingPathComponent(slug(id), isDirectory: true)
    }

    static func iconURL(_ id: String) -> URL {
        directory(for: id).appendingPathComponent("icon.png")
    }

    // runs blocking source work on its own thread with room for deep calls
    static func run<T>(_ work: @escaping () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            let thread = Thread {
                do {
                    continuation.resume(returning: try work())
                } catch {
                    continuation.resume(throwing: error)
                }
            }
            thread.stackSize = 8 << 20
            thread.qualityOfService = .userInitiated
            thread.start()
        }
    }

    // source lists

    private static let reposKey = "sourceLists"

    static var repos: [SourceRepo] {
        guard let data = UserDefaults.standard.data(forKey: reposKey) else { return [] }
        return (try? JSONDecoder().decode([SourceRepo].self, from: data)) ?? []
    }

    private static func save(_ repos: [SourceRepo]) {
        UserDefaults.standard.set(try? JSONEncoder().encode(repos), forKey: reposKey)
    }

    private static let session: URLSession = {
        let configuration = URLSessionConfiguration.default
        configuration.timeoutIntervalForRequest = 40
        configuration.httpAdditionalHeaders = ["User-Agent": WeebCentral.userAgent]
        return URLSession(configuration: configuration)
    }()

    private static func download(_ url: URL) async throws -> Data {
        if OfflineMode.isForced {
            throw URLError(.notConnectedToInternet)
        }
        let (data, response) = try await session.data(from: url)
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            throw SourceListError.text("HTTP \(http.statusCode)")
        }
        return data
    }

    // the addresses a list could be at: what was typed, or its index file
    static func candidates(_ typed: String) -> [String] {
        let trimmed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        let url = trimmed.contains("://") ? trimmed : "https://\(trimmed)"
        let lower = url.lowercased()
        if lower.hasSuffix(".json") || lower.contains(".json?") {
            return [url]
        }
        // a github repository page: its list is the index file on the main branch
        let github = "https://github.com/"
        if lower.hasPrefix(github) {
            var path = String(url.dropFirst(github.count))
            while path.hasSuffix("/") { path.removeLast() }
            if path.split(separator: "/").count == 2 {
                return ["main", "master"].flatMap { branch in
                    ["index.min.json", "index.json"].map { "https://raw.githubusercontent.com/\(path)/\(branch)/\($0)" }
                }
            }
        }
        let base = url.hasSuffix("/") ? url : url + "/"
        return [base + "index.min.json", base + "index.json", url]
    }

    private struct ListEntry: Decodable {
        var id: String
        var name: String
        var version: Int?
        var iconURL: String?
        var downloadURL: String?
        var languages: [String]?
        var contentRating: Int?
        // the old format
        var lang: String?
        var file: String?
        var icon: String?
        var nsfw: Int?
    }

    private struct NewList: Decodable {
        var name: String?
        var sources: [ListEntry]
    }

    static func parseList(_ data: Data, url: String) throws -> (name: String, sources: [AvailableSource]) {
        let decoder = JSONDecoder()
        let name: String?
        let entries: [ListEntry]
        let legacy: Bool
        if let list = try? decoder.decode(NewList.self, from: data) {
            (name, entries, legacy) = (list.name, list.sources, false)
        } else if let list = try? decoder.decode([ListEntry].self, from: data) {
            (name, entries, legacy) = (nil, list, true)
        } else {
            throw SourceListError.notAList
        }
        let base = URL(string: url)
        func resolve(_ path: String) -> URL? {
            URL(string: path, relativeTo: base)?.absoluteURL
        }
        let sources: [AvailableSource] = entries.compactMap { entry in
            let old = entry.downloadURL == nil
            let download: URL?
            if let path = entry.downloadURL {
                download = resolve(path)
            } else if let file = entry.file {
                download = resolve("sources/\(file)")
            } else {
                download = nil
            }
            guard let download else { return nil }
            let icon = entry.iconURL.flatMap(resolve) ?? entry.icon.flatMap { resolve("icons/\($0)") }
            var languages = entry.languages ?? []
            if languages.isEmpty, let lang = entry.lang {
                languages = [lang]
            }
            return AvailableSource(
                id: entry.id,
                name: entry.name,
                version: entry.version ?? 0,
                icon: icon,
                download: download,
                languages: languages,
                contentRating: old ? (entry.nsfw ?? 0) : (entry.contentRating ?? 0),
                repo: url,
                legacy: legacy || old
            )
        }
        let title = name?.trimmingCharacters(in: .whitespaces) ?? ""
        return (title.isEmpty ? (base?.host ?? url) : title, sources)
    }

    static func fetchList(_ typed: String) async throws -> (SourceRepo, [AvailableSource]) {
        var last: Error = SourceListError.notAList
        for candidate in candidates(typed) {
            guard let url = URL(string: candidate) else { continue }
            do {
                let parsed = try parseList(try await download(url), url: candidate)
                return (SourceRepo(url: candidate, name: parsed.name), parsed.sources)
            } catch {
                last = error
            }
        }
        throw last
    }

    @discardableResult
    static func addRepo(_ typed: String) async throws -> SourceRepo {
        let (repo, _) = try await fetchList(typed)
        var list = repos.filter { $0.url != repo.url }
        list.append(repo)
        save(list)
        return repo
    }

    static func removeRepo(_ url: String) {
        save(repos.filter { $0.url != url })
    }

    // every source of every list, the newest version where a source is in several
    static func available() async -> (sources: [AvailableSource], errors: [String]) {
        var found: [String: AvailableSource] = [:]
        var errors: [String] = []
        for repo in repos {
            do {
                let (_, sources) = try await fetchList(repo.url)
                for source in sources {
                    if let known = found[source.id], !(known.version < source.version || (known.legacy && !source.legacy)) {
                        continue
                    }
                    found[source.id] = source
                }
            } catch {
                errors.append("\(repo.name): \(error.localizedDescription)")
            }
        }
        let list = found.values.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        return (list, errors)
    }

    // installed sources

    private static let lock = NSLock()
    nonisolated(unsafe) private static var installedCache: [InstalledSource]?
    nonisolated(unsafe) private static var modules: [String: (version: Int, module: Module)] = [:]

    static var installed: [InstalledSource] {
        lock.lock()
        defer { lock.unlock() }
        if let installedCache {
            return installedCache
        }
        let folders = (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        let list = folders
            .compactMap { try? Data(contentsOf: $0.appendingPathComponent("meta.json")) }
            .compactMap { try? JSONDecoder().decode(InstalledSource.self, from: $0) }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        installedCache = list
        return list
    }

    static func installedSource(_ id: String) -> InstalledSource? {
        installed.first { $0.id == id }
    }

    static func installedSource(of seriesOrChapter: String) -> InstalledSource? {
        guard seriesOrChapter.hasPrefix(prefix), let dash = seriesOrChapter.lastIndex(of: "-") else { return nil }
        let wanted = String(seriesOrChapter[seriesOrChapter.index(seriesOrChapter.startIndex, offsetBy: prefix.count)..<dash])
        return installed.first { slug($0.id) == wanted }
    }

    private static func forgetInstalled(_ id: String? = nil) {
        lock.lock()
        installedCache = nil
        if let id {
            modules[id] = nil
        }
        lock.unlock()
        if let id {
            SourceDefaults.forget(id)
        }
        DispatchQueue.main.async {
            NotificationCenter.default.post(name: changed, object: nil)
        }
    }

    // the parsed program of a source, kept while its version stays
    static func module(for source: InstalledSource) throws -> Module {
        lock.lock()
        if let cached = modules[source.id], cached.version == source.version {
            lock.unlock()
            return cached.module
        }
        lock.unlock()
        let data = try Data(contentsOf: directory(for: source.id).appendingPathComponent("main.wasm"))
        let module = try parseWasm(bytes: [UInt8](data))
        lock.lock()
        modules[source.id] = (source.version, module)
        lock.unlock()
        return module
    }

    private struct SourceFile: Decodable {
        struct Info: Decodable {
            var id: String
            var name: String
            var version: Int?
            var url: String?
            var urls: [String]?
            var languages: [String]?
            var contentRating: Int?
        }

        struct Listing: Decodable {
            var id: String
            var name: String?
            var kind: Int?
        }

        struct Config: Decodable {
            var languageSelectType: String?
        }

        var info: Info
        var listings: [Listing]?
        var config: Config?
    }

    // reads a downloaded package: source.json says what it is, main.wasm is the program
    static func unpack(_ package: Data, repo: String?) throws -> InstalledSource {
        guard let zip = try? ZipArchive(data: package) else { throw SourceListError.notASource }
        let wanted: Set<String> = ["main.wasm", "source.json", "settings.json", "filters.json", "icon.png"]
        var files: [String: Data] = [:]
        for entry in zip.entries where !entry.isDirectory {
            let name = String(entry.name.split(separator: "/").last ?? "")
            guard wanted.contains(name) else { continue }
            files[name] = try zip.extract(entry)
        }
        guard let json = files["source.json"],
              let info = try? JSONDecoder().decode(SourceFile.self, from: json),
              files["main.wasm"] != nil
        else { throw SourceListError.notASource }
        let source = InstalledSource(
            id: info.info.id,
            name: info.info.name,
            version: info.info.version ?? 0,
            languages: info.info.languages ?? [],
            url: info.info.url ?? info.info.urls?.first ?? "",
            urls: info.info.urls ?? [],
            contentRating: info.info.contentRating ?? 0,
            listings: (info.listings ?? []).map { SourceListing(id: $0.id, name: $0.name ?? $0.id, kind: UInt8(clamping: $0.kind ?? 0)) },
            repo: repo,
            singleLanguage: info.config?.languageSelectType != "multi"
        )
        let manager = FileManager.default
        let folder = directory(for: source.id)
        let staging = root.appendingPathComponent(".\(slug(source.id))-new", isDirectory: true)
        try? manager.removeItem(at: staging)
        try manager.createDirectory(at: staging, withIntermediateDirectories: true)
        for (name, data) in files {
            try data.write(to: staging.appendingPathComponent(name))
        }
        try JSONEncoder().encode(source).write(to: staging.appendingPathComponent("meta.json"))
        // what the source remembered (settings, logins) carries over to the new version
        if let saved = try? Data(contentsOf: folder.appendingPathComponent("defaults.json")) {
            try? saved.write(to: staging.appendingPathComponent("defaults.json"))
        }
        try? manager.removeItem(at: folder)
        try manager.moveItem(at: staging, to: folder)
        forgetInstalled(source.id)
        // a source that can't even start is no use, better to say so now
        do {
            _ = try SourceRunner(source)
        } catch {
            try? manager.removeItem(at: folder)
            forgetInstalled(source.id)
            throw error
        }
        return source
    }

    // the source the app suggests first, from Yomikaze's own list
    static let recommended = "en.weebcentral"
    static let recommendedName = "Weeb Central"
    static let recommendedIcon = URL(string: "https://raw.githubusercontent.com/itskairo25/yomikaze-sources/main/icons/en.weebcentral-v8.png")

    // adds Yomikaze's list when it's missing and installs the recommended source from it
    @discardableResult
    static func installRecommended() async throws -> InstalledSource {
        let listed = repos.contains(where: { $0.url == yomikazeList })
        let (_, sources) = try await (listed ? fetchList(yomikazeList) : addRepoWithSources(yomikazeList))
        guard let wanted = sources.filter({ $0.id == recommended && !$0.legacy }).max(by: { $0.version < $1.version }) else {
            throw SourceListError.text(tr("The recommended source isn't in the list right now."))
        }
        return try await install(wanted)
    }

    private static func addRepoWithSources(_ typed: String) async throws -> (SourceRepo, [AvailableSource]) {
        let (repo, sources) = try await fetchList(typed)
        save(repos.filter { $0.url != repo.url } + [repo])
        return (repo, sources)
    }

    @discardableResult
    static func install(_ available: AvailableSource) async throws -> InstalledSource {
        if available.legacy {
            throw SourceListError.text(tr("This source was made for an older version of the format and can't run here."))
        }
        let package = try await download(available.download)
        let source = try await run { try unpack(package, repo: available.repo) }
        AppLog.info("installed source \(source.id) v\(source.version)")
        return source
    }

    static func uninstall(_ id: String) {
        try? FileManager.default.removeItem(at: directory(for: id))
        forgetInstalled(id)
    }

    // settings.json's defaults, plus the languages and address every source can ask for
    static func declaredDefaults(_ source: InstalledSource) -> [String: SourceValue] {
        var values: [String: SourceValue] = [
            "languages": .list(source.singleLanguage ? Array(source.languages.prefix(1)) : source.languages),
            "url": .text(source.url),
        ]
        func walk(_ items: [Any]) {
            for case let item as [String: Any] in items {
                if let children = item["items"] as? [Any] {
                    walk(children)
                }
                guard let key = item["key"] as? String, let fallback = item["default"] else { continue }
                if item["type"] as? String == "stepper", let number = fallback as? NSNumber {
                    values[key] = .float(number.floatValue)
                } else if let value = SourceValue(json: fallback) {
                    values[key] = value
                }
            }
        }
        if let data = try? Data(contentsOf: directory(for: source.id).appendingPathComponent("settings.json")),
           let items = try? JSONSerialization.jsonObject(with: data) as? [Any]
        {
            walk(items)
        }
        return values
    }
}

// the series and chapters sources hand out

final class SourceStore: @unchecked Sendable {
    static let shared = SourceStore()

    struct Series: Codable, Sendable {
        var source: String
        var manga: SourceManga
    }

    struct ChapterRecord: Codable, Sendable {
        var series: String
        var chapter: SourceChapter
    }

    private struct Saved: Codable {
        var series: [String: Series] = [:]
        var chapters: [String: ChapterRecord] = [:]
    }

    private let lock = NSLock()
    private var saved: Saved
    private var saveScheduled = false
    private let saveQueue = DispatchQueue(label: "SourceStore.save", qos: .utility)
    // image address -> the source and what it said to fetch it with
    private var images: [String: (source: String, context: [String: String]?)] = [:]
    private let file: URL

    init() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        file = support.appendingPathComponent("extensions.json")
        saved = (try? JSONDecoder().decode(Saved.self, from: Data(contentsOf: file))) ?? Saved()
        // whatever is still waiting is written before the app can be closed
        NotificationCenter.default.addObserver(forName: Notification.Name("UIApplicationDidEnterBackgroundNotification"), object: nil, queue: nil) { [weak self] _ in
            self?.flush()
        }
        for record in saved.series.values {
            if let cover = record.manga.cover {
                images[cover] = (record.source, nil)
            }
        }
    }

    func series(_ id: String) -> Series? {
        lock.lock()
        defer { lock.unlock() }
        return saved.series[id]
    }

    func chapter(_ id: String) -> ChapterRecord? {
        lock.lock()
        defer { lock.unlock() }
        return saved.chapters[id]
    }

    func update(series: [String: Series], chapters: [String: ChapterRecord] = [:]) {
        lock.lock()
        for record in series.values {
            if let cover = record.manga.cover, images[cover] == nil {
                images[cover] = (record.source, nil)
            }
        }
        saved.series.merge(series) { _, new in new }
        saved.chapters.merge(chapters) { _, new in new }
        let schedule = !saveScheduled
        saveScheduled = true
        lock.unlock()
        // the file holds every series seen, so it's written once things calm down instead of after every page
        if schedule {
            saveQueue.asyncAfter(deadline: .now() + 1.5) { [self] in
                flush()
            }
        }
    }

    func flush() {
        lock.lock()
        guard saveScheduled else {
            lock.unlock()
            return
        }
        saveScheduled = false
        let snapshot = saved
        lock.unlock()
        if let data = try? JSONEncoder().encode(snapshot) {
            try? data.write(to: file, options: .atomic)
        }
    }

    func rememberImage(_ url: String, source: String, context: [String: String]?) {
        lock.lock()
        images[url] = (source, context)
        lock.unlock()
    }

    func image(_ url: String) -> (source: String, context: [String: String]?)? {
        lock.lock()
        defer { lock.unlock() }
        return images[url]
    }
}

// browsing and reading

extension SourceManager {
    private static func statusText(_ status: UInt8) -> String {
        switch status {
        case 1: return "Ongoing"
        case 2: return "Completed"
        case 3: return "Cancelled"
        case 4: return "Hiatus"
        default: return ""
        }
    }

    // remembers what a source found, so it can be opened, saved and read
    private static func register(_ source: InstalledSource, _ page: SourceMangaPage) -> ResultPage {
        var records: [String: SourceStore.Series] = [:]
        var items: [MangaSummary] = []
        var seen = Set<String>()
        for found in page.entries {
            let id = seriesID(source: source.id, key: found.key)
            guard seen.insert(id).inserted else { continue }
            var manga = found
            // what was already known stays when a list only gives the title and cover
            if let old = SourceStore.shared.series(id) {
                manga = old.manga
                manga.title = found.title
                if found.cover != nil {
                    manga.cover = found.cover
                }
            }
            manga.chapters = nil
            records[id] = SourceStore.Series(source: source.id, manga: manga)
            let status = statusText(found.status)
            items.append(MangaSummary(id: id, title: found.title, status: status.isEmpty ? nil : tr(status), type: source.name))
        }
        SourceStore.shared.update(series: records)
        return ResultPage(items: items, hasMore: page.hasNextPage)
    }

    static func search(source id: String, query: String?, page: Int) async throws -> ResultPage {
        guard let source = installedSource(id) else { throw SourceListError.removed }
        let found = try await run { () throws -> SourceMangaPage in
            let runner = try SourceRunner(source)
            let found = try runner.search(query, page: page)
            // some sources list nothing without a search, their own first listing is the catalog then
            let empty = query?.trimmingCharacters(in: .whitespaces).isEmpty ?? true
            if empty, found.entries.isEmpty, runner.exports("get_manga_list"), let first = source.listings.first {
                return try runner.listing(first, page: page)
            }
            return found
        }
        return register(source, found)
    }

    // a search with filters, like a sort order or a genre, already encoded
    static func filtered(source id: String, filters: [UInt8], page: Int) async throws -> ResultPage {
        guard let source = installedSource(id) else { throw SourceListError.removed }
        let found = try await run { () throws -> SourceMangaPage in
            try SourceRunner(source).search(nil, page: page, filters: filters)
        }
        return register(source, found)
    }

    static func listing(source id: String, listing: SourceListing, page: Int) async throws -> ResultPage {
        guard let source = installedSource(id) else { throw SourceListError.removed }
        let found = try await run { () throws -> SourceMangaPage in
            let runner = try SourceRunner(source)
            return runner.exports("get_manga_list") ? try runner.listing(listing, page: page) : try runner.search(nil, page: page)
        }
        return register(source, found)
    }

    private static func stored(_ mangaID: String) throws -> (InstalledSource, SourceStore.Series) {
        guard let record = SourceStore.shared.series(mangaID),
              let source = installedSource(record.source) ?? installedSource(of: mangaID)
        else { throw SourceListError.removed }
        return (source, record)
    }

    static func coverURL(_ mangaID: String) -> URL {
        if let cover = SourceStore.shared.series(mangaID)?.manga.cover, let url = URL(string: cover) {
            return url
        }
        return URL(string: "https://source.invalid/cover")!
    }

    static func seriesURL(_ mangaID: String) -> URL? {
        guard let link = SourceStore.shared.series(mangaID)?.manga.url, link.hasPrefix("http") else { return nil }
        return URL(string: link)
    }

    private static func merge(_ into: inout SourceManga, _ from: SourceManga) {
        if !from.title.isEmpty { into.title = from.title }
        if let value = from.cover { into.cover = value }
        if let value = from.artists { into.artists = value }
        if let value = from.authors { into.authors = value }
        if let value = from.description { into.description = value }
        if let value = from.url { into.url = value }
        if let value = from.tags { into.tags = value }
        if let value = from.nextUpdateTime { into.nextUpdateTime = value }
        into.status = from.status
        into.contentRating = from.contentRating
        into.viewer = from.viewer
        into.updateStrategy = from.updateStrategy
    }

    static func detail(_ mangaID: String) async throws -> MangaDetail {
        var (source, record) = try stored(mangaID)
        do {
            let known = record.manga
            let fresh = try await run { try SourceRunner(source).update(known, details: true, chapters: false) }
            merge(&record.manga, fresh)
            record.manga.chapters = nil
            SourceStore.shared.update(series: [mangaID: record])
        } catch {
            // what's known is still worth showing
            guard record.manga.description != nil else { throw error }
            AppLog.warn("\(mangaID): \(error.localizedDescription)")
        }
        let manga = record.manga
        var authors = manga.authors ?? []
        for artist in manga.artists ?? [] where !authors.contains(artist) {
            authors.append(artist)
        }
        return MangaDetail(
            id: mangaID,
            title: manga.title,
            authors: authors,
            tags: manga.tags ?? [],
            type: source.name,
            status: tr(statusText(manga.status)),
            released: "",
            official: false,
            adult: manga.contentRating == 3,
            summary: manga.description.map(OPDSParser.plain) ?? ""
        )
    }

    private static func number(_ value: Float) -> String {
        value.rounded() == value ? String(Int(value)) : String(value)
    }

    static func chapterName(_ chapter: SourceChapter) -> String {
        var parts: [String] = []
        if let volume = chapter.volumeNumber {
            parts.append("\(tr("Vol.")) \(number(volume))")
        }
        if let value = chapter.chapterNumber {
            parts.append("\(tr("Chapter")) \(number(value))")
        }
        let title = chapter.title?.trimmingCharacters(in: .whitespacesAndNewlines)
        let named = (title?.isEmpty ?? true) ? nil : title
        if parts.isEmpty {
            return named ?? tr("Chapter")
        }
        if let named, !parts.contains(where: { named.contains($0) }) {
            return "\(parts.joined(separator: " ")): \(named)"
        }
        return parts.joined(separator: " ")
    }

    static func chapters(_ mangaID: String) async throws -> [Chapter] {
        var (source, record) = try stored(mangaID)
        let known = record.manga
        let fresh = try await run { try SourceRunner(source).update(known, details: false, chapters: true) }
        let list = fresh.chapters ?? []
        merge(&record.manga, fresh)
        record.manga.chapters = nil
        var chapters: [Chapter] = []
        var records: [String: SourceStore.ChapterRecord] = [:]
        for chapter in list where !chapter.locked {
            let id = chapterID(source: source.id, manga: record.manga.key, key: chapter.key)
            guard records[id] == nil else { continue }
            let date = chapter.dateUploaded.map { Date(timeIntervalSince1970: TimeInterval($0)) }
            chapters.append(Chapter(id: id, name: chapterName(chapter), date: date))
            records[id] = SourceStore.ChapterRecord(series: mangaID, chapter: chapter)
        }
        SourceStore.shared.update(series: [mangaID: record], chapters: records)
        return chapters
    }

    static func mangaID(ofChapter chapterID: String) -> String? {
        SourceStore.shared.chapter(chapterID)?.series
    }

    static func pages(_ chapterID: String) async throws -> [URL] {
        guard let chapter = SourceStore.shared.chapter(chapterID) else { throw SourceListError.removed }
        let (source, record) = try stored(chapter.series)
        let manga = record.manga
        let pages = try await run { try SourceRunner(source).pages(manga, chapter: chapter.chapter) }
        var urls: [URL] = []
        for page in pages {
            if case .url(let link, let context) = page.content, let url = URL(string: link) {
                SourceStore.shared.rememberImage(link, source: source.id, context: context)
                urls.append(url)
            }
        }
        guard !urls.isEmpty else {
            throw SourceListError.text(tr("This chapter's pages can't be shown here yet."))
        }
        return urls
    }

    // images of source series are fetched the way their source says, nil for other images
    static func imageRequest(_ url: URL) async -> URLRequest? {
        guard let known = SourceStore.shared.image(url.absoluteString), let source = installedSource(known.source) else { return nil }
        let asked: SourceRequest? = try? await run { () throws -> SourceRequest? in
            let runner = try SourceRunner(source)
            guard runner.exports("get_image_request") else { return nil }
            return try runner.imageRequest(url.absoluteString, context: known.context)
        }
        var request = URLRequest(url: asked?.url ?? url)
        request.timeoutInterval = 30
        request.setValue(WeebCentral.userAgent, forHTTPHeaderField: "User-Agent")
        if let asked {
            request.httpMethod = asked.method
            request.httpBody = asked.body
            for (key, value) in asked.headers {
                request.setValue(value, forHTTPHeaderField: key)
            }
        } else if !source.url.isEmpty {
            var base = source.url
            while base.hasSuffix("/") { base.removeLast() }
            request.setValue(base + "/", forHTTPHeaderField: "Referer")
        }
        return request
    }
}
