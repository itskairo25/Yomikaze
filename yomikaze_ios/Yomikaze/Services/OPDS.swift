import CryptoKit
import Foundation
import Security

// your own manga servers: komga, kavita, calibre-web, suwayomi and anything else that speaks opds 1.x.
// a feed whose entries are books is a series here, and its books are the chapters.
// series and chapter ids look like opds-<server>-<hash>, what they point at is kept in opds.json.

struct OPDSServer: Codable, Identifiable, Hashable, Sendable {
    var id: String
    var name: String
    var url: String
    var username: String = ""

    var rootURL: URL? {
        URL(string: url.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    var host: String {
        rootURL?.host() ?? url
    }
}

struct OPDSLink: Hashable, Sendable {
    var rel: String
    // absolute, but kept as text because stream links carry {pageNumber}
    var href: String
    var type: String
    var title: String?
    var count: Int?

    var url: URL? {
        URL(string: href)
    }
}

struct OPDSEntry: Hashable, Sendable, Identifiable {
    var id: String = ""
    var title: String = ""
    var updated: Date?
    var summary: String = ""
    var authors: [String] = []
    var links: [OPDSLink] = []

    static let streamRel = "http://vaemendis.net/opds-pse/stream"

    var stream: OPDSLink? {
        links.first { $0.rel == Self.streamRel && ($0.count ?? 0) > 0 }
    }

    var acquisition: OPDSLink? {
        let list = links.filter { $0.rel.hasPrefix("http://opds-spec.org/acquisition") }
        return list.first { OPDS.isArchive($0) } ?? list.first
    }

    var cover: String? {
        let full = links.first { $0.rel == "http://opds-spec.org/image" || $0.rel == "x-stanza-cover-image" }
        return (full ?? thumbnailLink)?.href
    }

    var thumbnail: String? {
        thumbnailLink?.href ?? cover
    }

    private var thumbnailLink: OPDSLink? {
        links.first { $0.rel == "http://opds-spec.org/image/thumbnail" || $0.rel == "http://opds-spec.org/thumbnail" || $0.rel == "x-stanza-cover-image-thumbnail" }
    }

    var navigation: OPDSLink? {
        links.first { link in
            link.type.contains("atom+xml") && !link.rel.contains("acquisition") && !link.rel.contains("image")
        }
    }

    var isBook: Bool {
        stream != nil || acquisition != nil
    }
}

struct OPDSFeed: Sendable {
    var title: String = ""
    var entries: [OPDSEntry] = []
    var links: [OPDSLink] = []

    var next: URL? {
        links.first { $0.rel == "next" }?.url
    }

    var search: OPDSLink? {
        links.first { $0.rel == "search" }
    }

    var books: [OPDSEntry] {
        entries.filter(\.isBook)
    }

    var folders: [OPDSEntry] {
        entries.filter { !$0.isBook && $0.navigation != nil }
    }
}

enum OPDSError: LocalizedError {
    case noServer
    case unauthorized
    case notCatalog
    case unsupportedBook
    case badStatus(Int)

    var errorDescription: String? {
        switch self {
        case .noServer:
            return tr("This source was removed from Settings.")
        case .unauthorized:
            return tr("The server didn't accept the username or password.")
        case .notCatalog:
            return tr("That address isn't an OPDS catalog. Check the address in Settings.")
        case .unsupportedBook:
            return tr("This book's format can't be read here, only CBZ and ZIP.")
        case .badStatus(let code):
            return tr("The server answered with an error (HTTP {code}).", ["code": code])
        }
    }
}

enum OPDS {
    static let prefix = "opds-"
    private static let serversKey = "opdsServers"

    static func isOPDS(_ id: String) -> Bool {
        id.hasPrefix(prefix)
    }

    static func serverID(of id: String) -> String {
        String(id.dropFirst(prefix.count).prefix { $0 != "-" })
    }

    static func isArchive(_ link: OPDSLink) -> Bool {
        let type = link.type.lowercased()
        let path = (link.url?.path ?? link.href).lowercased()
        return type.contains("zip") || type.contains("cbz") || path.hasSuffix(".cbz") || path.hasSuffix(".zip")
    }

    // servers

    static var servers: [OPDSServer] {
        guard let data = UserDefaults.standard.data(forKey: serversKey),
              let list = try? JSONDecoder().decode([OPDSServer].self, from: data) else { return [] }
        return list
    }

    static func server(_ id: String) -> OPDSServer? {
        servers.first { $0.id == id }
    }

    static func save(_ server: OPDSServer, password: String?) {
        var list = servers
        if let index = list.firstIndex(where: { $0.id == server.id }) {
            // a new address for the same server keeps its series working
            if let old = list[index].rootURL, let new = server.rootURL, origin(old) != origin(new) {
                OPDSStore.shared.rebase(server: server.id, from: written(old), to: written(new))
            }
            list[index] = server
        } else {
            list.append(server)
        }
        store(list)
        if let password {
            OPDSKeychain.set(password.isEmpty ? nil : password, account: server.id)
        }
        forgetAuth()
    }

    static func remove(_ server: OPDSServer) {
        store(servers.filter { $0.id != server.id })
        OPDSKeychain.set(nil, account: server.id)
        OPDSStore.shared.removeServer(server.id)
        forgetAuth()
    }

    static func password(_ server: OPDSServer) -> String {
        OPDSKeychain.get(account: server.id) ?? ""
    }

    static func newID() -> String {
        String(UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased().prefix(8))
    }

    private static func store(_ list: [OPDSServer]) {
        if let data = try? JSONEncoder().encode(list) {
            UserDefaults.standard.set(data, forKey: serversKey)
        }
    }

    // sign in

    private static let authLock = NSLock()
    nonisolated(unsafe) private static var authByOrigin: [String: String]?

    private static func origin(_ url: URL) -> String {
        "\(url.scheme ?? "")://\(url.host() ?? ""):\(url.port ?? (url.scheme == "https" ? 443 : 80))"
    }

    // scheme, host and port as they start a link
    private static func written(_ url: URL) -> String {
        "\(url.scheme ?? "http")://\(url.host() ?? "")" + (url.port.map { ":\($0)" } ?? "")
    }

    static func basic(_ username: String, _ password: String) -> String? {
        guard !username.isEmpty else { return nil }
        return "Basic " + Data("\(username):\(password)".utf8).base64EncodedString()
    }

    private static func forgetAuth() {
        authLock.lock()
        authByOrigin = nil
        authLock.unlock()
    }

    // the sign in of the server the address belongs to, also for its images
    static func authorization(for url: URL) -> String? {
        authLock.lock()
        defer { authLock.unlock() }
        if authByOrigin == nil {
            var map: [String: String] = [:]
            for server in servers {
                guard let root = server.rootURL, let header = basic(server.username, password(server)) else { continue }
                map[origin(root)] = header
            }
            authByOrigin = map
        }
        return authByOrigin?[origin(url)]
    }

    static func request(_ url: URL, authorization: String? = nil) -> URLRequest {
        var request = URLRequest(url: url)
        // an empty sign in means none, for testing a server before it is saved
        if let header = authorization ?? self.authorization(for: url), !header.isEmpty {
            request.setValue(header, forHTTPHeaderField: "Authorization")
        }
        return request
    }

    // fetching

    private static let session: URLSession = {
        let configuration = URLSessionConfiguration.default
        configuration.timeoutIntervalForRequest = 30
        configuration.httpAdditionalHeaders = [
            "User-Agent": "Yomikaze",
            "Accept": "application/atom+xml, application/xml;q=0.9, */*;q=0.8",
        ]
        return URLSession(configuration: configuration)
    }()

    static func fetch(_ url: URL, authorization: String? = nil) async throws -> Data {
        if OfflineMode.isForced {
            throw URLError(.notConnectedToInternet)
        }
        do {
            let (data, response) = try await session.data(for: request(url, authorization: authorization))
            guard let http = response as? HTTPURLResponse else { throw OPDSError.notCatalog }
            if http.statusCode == 401 || http.statusCode == 403 {
                throw OPDSError.unauthorized
            }
            guard (200..<300).contains(http.statusCode) else { throw OPDSError.badStatus(http.statusCode) }
            return data
        } catch {
            if !(error is CancellationError) && (error as? URLError)?.code != .cancelled {
                AppLog.warn("opds \(url.host() ?? "") \(url.path) failed: \(error.localizedDescription)")
            }
            throw error
        }
    }

    static func feed(_ url: URL, authorization: String? = nil) async throws -> OPDSFeed {
        let data = try await fetch(url, authorization: authorization)
        return try OPDSParser.feed(data, base: url)
    }

    // the server's search, from an opensearch description or a template link
    static func searchURL(_ feed: OPDSFeed, query: String) async -> URL? {
        guard let link = feed.search else { return nil }
        var template = link.href
        if link.type.contains("opensearchdescription"), let url = link.url,
           let data = try? await fetch(url) {
            guard let found = OPDSParser.searchTemplate(data, base: url) else { return nil }
            template = found
        }
        guard template.contains("{searchTerms}") else { return nil }
        let term = query.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? query
        var filled = template.replacingOccurrences(of: "{searchTerms}", with: term)
        // optional parameters like {startPage?} are left out
        filled = filled.replacingOccurrences(of: "\\{[^}]*\\}", with: "", options: .regularExpression)
        return URL(string: filled)
    }

    // series and books

    private static func hash(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    static func seriesID(server: String, feed: URL) -> String {
        "\(prefix)\(server)-s\(hash(feed.absoluteString))"
    }

    static func bookID(server: String, entry: OPDSEntry) -> String {
        let key = entry.id.isEmpty ? (entry.stream?.href ?? entry.acquisition?.href ?? entry.title) : entry.id
        return "\(prefix)\(server)-b\(hash(key))"
    }

    // remembers a feed of books as a series, so it can be opened, saved and read
    @discardableResult
    static func register(_ feed: OPDSFeed, url: URL, server: OPDSServer, info: OPDSEntry? = nil) -> MangaSummary {
        let id = seriesID(server: server.id, feed: url)
        let old = OPDSStore.shared.series(id)
        let books = feed.books
        let series = OPDSStore.Series(
            server: server.id,
            feed: url.absoluteString,
            title: info?.title ?? (feed.title.isEmpty ? (old?.title ?? server.name) : feed.title),
            cover: info?.cover ?? old?.cover ?? books.first?.cover,
            summary: info.map(\.summary) ?? old?.summary ?? "",
            authors: info?.authors ?? old?.authors ?? books.first?.authors ?? []
        )
        OPDSStore.shared.update(series: [id: series], books: bookRecords(books, series: id, server: server.id))
        return MangaSummary(id: id, title: series.title, type: server.name, latestChapter: books.last?.title)
    }

    private static func bookRecords(_ books: [OPDSEntry], series: String, server: String) -> [String: OPDSStore.Book] {
        var records: [String: OPDSStore.Book] = [:]
        for entry in books {
            records[bookID(server: server, entry: entry)] = OPDSStore.Book(
                series: series,
                title: entry.title,
                stream: entry.stream?.href,
                count: entry.stream?.count,
                acquisition: entry.acquisition?.href,
                updated: entry.updated
            )
        }
        return records
    }

    static func coverURL(_ mangaID: String) -> URL {
        if let cover = OPDSStore.shared.series(mangaID)?.cover, let url = URL(string: cover) {
            return url
        }
        return URL(string: "https://opds.invalid/cover")!
    }

    static func detail(_ mangaID: String) throws -> MangaDetail {
        guard let series = OPDSStore.shared.series(mangaID) else { throw OPDSError.noServer }
        return MangaDetail(
            id: mangaID,
            title: series.title,
            authors: series.authors,
            tags: [],
            type: server(series.server)?.name ?? "OPDS",
            status: "",
            released: "",
            official: false,
            adult: false,
            summary: series.summary
        )
    }

    // the books of the series, newest first like the chapters of a website
    static func chapters(_ mangaID: String) async throws -> [Chapter] {
        guard let series = OPDSStore.shared.series(mangaID),
              let source = Self.server(series.server),
              var next = URL(string: series.feed) else { throw OPDSError.noServer }
        var books: [OPDSEntry] = []
        var seen: Set<URL> = []
        for _ in 0..<60 {
            seen.insert(next)
            let page = try await Self.feed(next)
            books += page.books
            guard let following = page.next, !seen.contains(following) else { break }
            next = following
        }
        OPDSStore.shared.update(series: [:], books: bookRecords(books, series: mangaID, server: source.id))
        return books.reversed().map { entry in
            Chapter(id: bookID(server: source.id, entry: entry), name: entry.title, date: entry.updated)
        }
    }

    static func mangaID(ofChapter chapterID: String) -> String? {
        OPDSStore.shared.book(chapterID)?.series
    }

    static func pages(_ chapterID: String) async throws -> [URL] {
        guard let book = OPDSStore.shared.book(chapterID) else { throw OPDSError.noServer }
        guard server(serverID(of: chapterID)) != nil else { throw OPDSError.noServer }
        // page by page when the server streams them
        if let stream = book.stream, let count = book.count, count > 0 {
            let template = stream.replacingOccurrences(of: "{maxWidth}", with: "1600")
            let pages = (0..<count).compactMap { URL(string: template.replacingOccurrences(of: "{pageNumber}", with: String($0))) }
            if pages.count == count {
                return pages
            }
        }
        guard let link = book.acquisition, let url = URL(string: link) else { throw OPDSError.unsupportedBook }
        return try await OPDSBooks.pages(chapterID, url: url)
    }
}

// books without page streaming are fetched whole and unpacked into the caches folder
enum OPDSBooks {
    private static let imageExtensions: Set<String> = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "heic", "avif"]

    private static var root: URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("OPDSBooks", isDirectory: true)
    }

    static func pages(_ chapterID: String, url: URL) async throws -> [URL] {
        let folder = root.appendingPathComponent(chapterID, isDirectory: true)
        if let ready = existing(folder) {
            return ready
        }
        let data = try await OPDS.fetch(url)
        return try await Task.detached(priority: .userInitiated) {
            try OPDSBooks.unpack(data, into: folder)
        }.value
    }

    private static func existing(_ folder: URL) -> [URL]? {
        let fileManager = FileManager.default
        guard fileManager.fileExists(atPath: folder.appendingPathComponent(".done").path),
              let names = try? fileManager.contentsOfDirectory(atPath: folder.path) else { return nil }
        let pages = names.filter { imageExtensions.contains(($0 as NSString).pathExtension.lowercased()) }.sorted()
        return pages.isEmpty ? nil : pages.map { folder.appendingPathComponent($0) }
    }

    private static func unpack(_ data: Data, into folder: URL) throws -> [URL] {
        let archive: ZipArchive
        do {
            archive = try ZipArchive(data: data)
        } catch {
            throw OPDSError.unsupportedBook
        }
        let images = archive.entries
            .filter { !$0.isDirectory && imageExtensions.contains(($0.name as NSString).pathExtension.lowercased()) }
            .filter { !$0.name.hasPrefix("__MACOSX") && !(($0.name as NSString).lastPathComponent.hasPrefix(".")) }
            .sorted { LocalLibrary.naturalLess($0.name, $1.name) }
        guard !images.isEmpty else { throw OPDSError.unsupportedBook }
        let fileManager = FileManager.default
        try? fileManager.removeItem(at: folder)
        try fileManager.createDirectory(at: folder, withIntermediateDirectories: true)
        var pages: [URL] = []
        for (index, entry) in images.enumerated() {
            let ext = (entry.name as NSString).pathExtension.lowercased()
            let file = folder.appendingPathComponent(String(format: "%04d.%@", index + 1, ext))
            try archive.extract(entry).write(to: file, options: .atomic)
            pages.append(file)
        }
        fileManager.createFile(atPath: folder.appendingPathComponent(".done").path, contents: Data())
        return pages
    }

    static func clear() {
        try? FileManager.default.removeItem(at: root)
    }
}

// what the opds ids point at
final class OPDSStore: @unchecked Sendable {
    static let shared = OPDSStore()

    struct Series: Codable, Sendable {
        var server: String
        var feed: String
        var title: String
        var cover: String?
        var summary: String
        var authors: [String]
    }

    struct Book: Codable, Sendable {
        var series: String
        var title: String
        var stream: String?
        var count: Int?
        var acquisition: String?
        var updated: Date?
    }

    private struct Saved: Codable {
        var series: [String: Series] = [:]
        var books: [String: Book] = [:]
    }

    private let lock = NSLock()
    private var saved: Saved
    private let file: URL

    init() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        file = support.appendingPathComponent("opds.json")
        saved = (try? JSONDecoder().decode(Saved.self, from: Data(contentsOf: file))) ?? Saved()
    }

    func series(_ id: String) -> Series? {
        lock.lock()
        defer { lock.unlock() }
        return saved.series[id]
    }

    func book(_ id: String) -> Book? {
        lock.lock()
        defer { lock.unlock() }
        return saved.books[id]
    }

    func update(series: [String: Series], books: [String: Book]) {
        lock.lock()
        saved.series.merge(series) { _, new in new }
        saved.books.merge(books) { _, new in new }
        let snapshot = saved
        lock.unlock()
        write(snapshot)
    }

    func rebase(server: String, from old: String, to new: String) {
        let start = OPDS.prefix + server + "-"
        func moved(_ link: String?) -> String? {
            guard let link, link.hasPrefix(old) else { return link }
            return new + link.dropFirst(old.count)
        }
        lock.lock()
        for (id, var series) in saved.series where id.hasPrefix(start) {
            series.feed = moved(series.feed) ?? series.feed
            series.cover = moved(series.cover)
            saved.series[id] = series
        }
        for (id, var book) in saved.books where id.hasPrefix(start) {
            book.stream = moved(book.stream)
            book.acquisition = moved(book.acquisition)
            saved.books[id] = book
        }
        let snapshot = saved
        lock.unlock()
        write(snapshot)
    }

    func removeServer(_ server: String) {
        let start = OPDS.prefix + server + "-"
        lock.lock()
        saved.series = saved.series.filter { !$0.key.hasPrefix(start) }
        saved.books = saved.books.filter { !$0.key.hasPrefix(start) }
        let snapshot = saved
        lock.unlock()
        write(snapshot)
    }

    private func write(_ snapshot: Saved) {
        if let data = try? JSONEncoder().encode(snapshot) {
            try? data.write(to: file, options: .atomic)
        }
    }
}

// opds passwords live in the keychain
enum OPDSKeychain {
    private static let service = "dev.kairo.yomikaze.opds"

    static func set(_ value: String?, account: String) {
        let match: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(match as CFDictionary)
        guard let value else { return }
        var add = match
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        add[kSecValueData as String] = Data(value.utf8)
        SecItemAdd(add as CFDictionary, nil)
    }

    static func get(account: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess, let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

// atom feeds, read without caring about namespace prefixes
final class OPDSParser: NSObject, XMLParserDelegate {
    private let base: URL
    private var result = OPDSFeed()
    private var entry: OPDSEntry?
    private var path: [String] = []
    private var text = ""
    private var sawFeed = false
    private var template: String?

    private init(base: URL) {
        self.base = base
    }

    static func feed(_ data: Data, base: URL) throws -> OPDSFeed {
        let delegate = OPDSParser(base: base)
        let parser = XMLParser(data: data)
        parser.delegate = delegate
        parser.parse()
        guard delegate.sawFeed else { throw OPDSError.notCatalog }
        return delegate.result
    }

    static func searchTemplate(_ data: Data, base: URL) -> String? {
        let delegate = OPDSParser(base: base)
        let parser = XMLParser(data: data)
        parser.delegate = delegate
        parser.parse()
        return delegate.template
    }

    private static func local(_ name: String) -> String {
        name.split(separator: ":").last.map(String.init) ?? name
    }

    private static let textElements: Set<String> = ["title", "id", "updated", "name", "summary", "content"]

    func parser(
        _ parser: XMLParser,
        didStartElement elementName: String,
        namespaceURI: String?,
        qualifiedName qName: String?,
        attributes attributeDict: [String: String] = [:]
    ) {
        let name = Self.local(elementName)
        var attributes: [String: String] = [:]
        for (key, value) in attributeDict {
            attributes[Self.local(key)] = value
        }
        path.append(name)
        if Self.textElements.contains(name) {
            text = ""
        }
        switch name {
        case "feed":
            sawFeed = true
        case "entry":
            entry = OPDSEntry()
        case "link":
            guard let href = attributes["href"], let resolved = resolve(href) else { break }
            let link = OPDSLink(
                rel: attributes["rel"] ?? "",
                href: resolved,
                type: attributes["type"] ?? "",
                title: attributes["title"],
                count: attributes["count"].flatMap { Int($0) }
            )
            if entry != nil {
                entry?.links.append(link)
            } else {
                result.links.append(link)
            }
        case "Url":
            if template == nil, (attributes["type"] ?? "").contains("atom"), let value = attributes["template"] {
                template = resolve(value)
            }
        default:
            break
        }
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        text += string
    }

    func parser(_ parser: XMLParser, foundCDATA CDATABlock: Data) {
        text += String(decoding: CDATABlock, as: UTF8.self)
    }

    func parser(_ parser: XMLParser, didEndElement elementName: String, namespaceURI: String?, qualifiedName qName: String?) {
        let name = Self.local(elementName)
        let parent = path.count >= 2 ? path[path.count - 2] : ""
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if entry != nil {
            switch name {
            case "title" where parent == "entry":
                entry?.title = value
            case "id" where parent == "entry":
                entry?.id = value
            case "updated" where parent == "entry":
                entry?.updated = Self.date(value)
            case "name" where parent == "author":
                if !value.isEmpty {
                    entry?.authors.append(value)
                }
            case "summary", "content":
                if entry?.summary.isEmpty == true {
                    entry?.summary = Self.plain(value)
                }
            case "entry":
                if let entry {
                    result.entries.append(entry)
                }
                entry = nil
            default:
                break
            }
        } else if name == "title" && parent == "feed" {
            result.title = value
        }
        if !path.isEmpty {
            path.removeLast()
        }
    }

    // stream templates keep their {placeholders} through resolving
    private func resolve(_ href: String) -> String? {
        let escaped = href
            .replacingOccurrences(of: "{", with: "%7B")
            .replacingOccurrences(of: "}", with: "%7D")
            .replacingOccurrences(of: " ", with: "%20")
        guard let url = URL(string: escaped, relativeTo: base)?.absoluteURL else { return nil }
        return url.absoluteString
            .replacingOccurrences(of: "%7B", with: "{")
            .replacingOccurrences(of: "%7D", with: "}")
    }

    private static func date(_ text: String) -> Date? {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = formatter.date(from: text) {
            return date
        }
        formatter.formatOptions = [.withInternetDateTime]
        return formatter.date(from: text)
    }

    // summaries are often html
    static func plain(_ html: String) -> String {
        var text = html.replacingOccurrences(of: "<br\\s*/?>|</p>", with: "\n", options: [.regularExpression, .caseInsensitive])
        text = text.replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
        for (entity, character) in [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&apos;", "'"), ("&nbsp;", " ")] {
            text = text.replacingOccurrences(of: entity, with: character)
        }
        text = text.replacingOccurrences(of: "[ \\t]+", with: " ", options: .regularExpression)
        text = text.replacingOccurrences(of: "\\n\\s*\\n+", with: "\n\n", options: .regularExpression)
        return text.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
