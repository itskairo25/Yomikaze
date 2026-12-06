import CryptoKit
import Foundation

// series imported from cbz or zip files. each file becomes a chapter, its pictures are unpacked
// into Application Support/Local/<series> so they open like downloaded chapters.
// local series have ids starting with "local-", the site never uses that. the layout is the
// same as in the windows app.
enum LocalLibrary {
    static let prefix = "local-"
    private static let imageExtensions: Set<String> = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "heic", "avif"]

    static func isLocal(_ id: String) -> Bool {
        id.hasPrefix(prefix)
    }

    private static var root: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let root = support.appendingPathComponent("Local", isDirectory: true)
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        return root
    }

    private static func folder(_ mangaID: String) -> URL {
        root.appendingPathComponent(String(mangaID.dropFirst(prefix.count)), isDirectory: true)
    }

    struct LocalChapter: Codable {
        var id: String
        var name: String
        // for ordering, nil keeps the import order
        var number: Double?
        // file names inside the chapter folder, in reading order
        var pages: [String]
        var addedAt: Int64

        enum CodingKeys: String, CodingKey {
            case id, name, number, pages
            case addedAt = "added_at"
        }
    }

    struct LocalSeries: Codable {
        var id: String
        var title: String
        var chapters: [LocalChapter]
    }

    private static func load(_ mangaID: String) -> LocalSeries? {
        guard let data = try? Data(contentsOf: folder(mangaID).appendingPathComponent("series.json")) else { return nil }
        return try? JSONDecoder().decode(LocalSeries.self, from: data)
    }

    private static func save(_ series: LocalSeries) throws {
        let directory = folder(series.id)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted]
        try encoder.encode(series).write(to: directory.appendingPathComponent("series.json"), options: .atomic)
        forgetCover(series.id)
    }

    // the container path changes between installs, so page links are made when asked for
    private static func pageURL(_ mangaID: String, chapter: LocalChapter, page: String) -> URL {
        folder(mangaID)
            .appendingPathComponent(String(chapter.id.dropFirst(prefix.count)), isDirectory: true)
            .appendingPathComponent(page)
    }

    // covers are asked for on every redraw, so the answer is kept
    private static let coverLock = NSLock()
    nonisolated(unsafe) private static var covers: [String: URL] = [:]

    private static func forgetCover(_ mangaID: String) {
        coverLock.lock()
        covers[mangaID] = nil
        coverLock.unlock()
    }

    // the first page of the first chapter is the cover
    static func coverURL(_ mangaID: String) -> URL {
        coverLock.lock()
        if let known = covers[mangaID] {
            coverLock.unlock()
            return known
        }
        coverLock.unlock()
        var url = folder(mangaID).appendingPathComponent("missing-cover")
        if let series = load(mangaID), let chapter = sorted(series).last, let page = chapter.pages.first {
            url = pageURL(mangaID, chapter: chapter, page: page)
        }
        coverLock.lock()
        covers[mangaID] = url
        coverLock.unlock()
        return url
    }

    // newest first, like the site's chapter lists
    private static func sorted(_ series: LocalSeries) -> [LocalChapter] {
        series.chapters.sorted { a, b in
            if let x = a.number, let y = b.number {
                return x > y
            }
            if a.addedAt != b.addedAt {
                return a.addedAt > b.addedAt
            }
            return naturalLess(b.name, a.name)
        }
    }

    private static var missing: LocalError {
        .message(tr("This imported series is missing its files."))
    }

    static func detail(_ mangaID: String) throws -> MangaDetail {
        guard let series = load(mangaID) else { throw missing }
        return MangaDetail(
            id: series.id,
            title: series.title,
            authors: [],
            tags: [],
            type: "Local",
            status: "",
            released: "",
            official: false,
            adult: false,
            summary: tr("Imported from {n} files on this iPhone.", ["n": series.chapters.count])
        )
    }

    static func chapters(_ mangaID: String) throws -> [Chapter] {
        guard let series = load(mangaID) else { throw missing }
        return sorted(series).map { item in
            Chapter(id: item.id, name: item.name, date: Date(timeIntervalSince1970: TimeInterval(item.addedAt)))
        }
    }

    // chapter ids are local-<series>-<chapter>, slugs never hold a dash
    static func mangaID(ofChapter chapterID: String) -> String {
        let rest = chapterID.dropFirst(prefix.count)
        guard let dash = rest.lastIndex(of: "-") else { return prefix + rest }
        return prefix + rest[..<dash]
    }

    static func pages(_ chapterID: String) throws -> [URL] {
        let mangaID = Self.mangaID(ofChapter: chapterID)
        guard let series = load(mangaID) else { throw missing }
        guard let chapter = series.chapters.first(where: { $0.id == chapterID }) else {
            throw LocalError.message(tr("This chapter's files are missing."))
        }
        guard !chapter.pages.isEmpty else { throw SourceError.empty }
        return chapter.pages.map { pageURL(mangaID, chapter: chapter, page: $0) }
    }

    static func delete(_ mangaID: String) {
        guard isLocal(mangaID) else { return }
        try? FileManager.default.removeItem(at: folder(mangaID))
        forgetCover(mangaID)
        AppLog.info("deleted imported series \(mangaID)")
    }

    // names

    struct Guess: Equatable {
        var series: String
        var chapter: String
        var number: Double?
    }

    private static let markPattern = try! NSRegularExpression(
        pattern: #"(?i)(?:^|[\s\-.#])(vol(?:ume)?\.?|v|ch(?:apter)?\.?|c|#)\s*(\d+(?:\.\d+)?)"#
    )
    private static let trailingPattern = try! NSRegularExpression(pattern: #"\s(\d+(?:\.\d+)?)\s*$"#)

    // what the file name says about the series and the chapter
    static func guess(_ fileName: String) -> Guess {
        let stem = ((fileName as NSString).deletingPathExtension).trimmingCharacters(in: .whitespaces)
        // scan groups in brackets don't belong to the title
        let clean = stem
            .replacingOccurrences(of: #"[\[\(\{][^\]\)\}]*[\]\)\}]"#, with: " ", options: .regularExpression)
            .replacingOccurrences(of: "_", with: " ")
        let text = clean as NSString
        let whole = NSRange(location: 0, length: text.length)
        var series = clean.trimmingCharacters(in: .whitespaces)
        var chapter = stem
        var number: Double?

        let marks = markPattern.matches(in: clean, range: whole)
        if let first = marks.first, let last = marks.last {
            // the last mark wins: "Series v02 c013" is chapter 13
            let tag = text.substring(with: last.range(at: 1)).lowercased()
            let digits = text.substring(with: last.range(at: 2))
            let value = Double(digits) ?? 0
            series = text.substring(to: first.range.location)
                .trimmingCharacters(in: CharacterSet.whitespaces.union(CharacterSet(charactersIn: "-.")))
            let volume = tag.hasPrefix("v")
            chapter = "\(volume ? "Volume" : "Chapter") \(withoutZeros(digits))"
            // volumes sort after loose chapters
            number = volume ? value * 1000 : value
        } else if let found = trailingPattern.firstMatch(in: clean, range: whole) {
            // "Series 012"
            let digits = text.substring(with: found.range(at: 1))
            series = text.substring(to: found.range.location).trimmingCharacters(in: .whitespaces)
            chapter = "Chapter \(withoutZeros(digits))"
            number = Double(digits)
        }
        if series.isEmpty {
            series = stem
        }
        return Guess(series: series, chapter: chapter, number: number)
    }

    // "007" reads as 7, "0.5" stays
    private static func withoutZeros(_ number: String) -> String {
        let trimmed = String(number.drop { $0 == "0" })
        if trimmed.isEmpty || trimmed.hasPrefix(".") {
            return "0" + trimmed
        }
        return trimmed
    }

    // numbers inside names compare by value, so page 10 comes after page 9
    static func naturalLess(_ a: String, _ b: String) -> Bool {
        a.localizedStandardCompare(b) == .orderedAscending
    }

    // <Series> and <Number> from a ComicInfo.xml, when the archive has one
    private static func comicInfo(_ xml: String) -> (series: String?, number: String?) {
        func field(_ name: String) -> String? {
            guard let open = xml.range(of: "<\(name)>"),
                  let close = xml.range(of: "</\(name)>", range: open.upperBound..<xml.endIndex)
            else { return nil }
            let value = xml[open.upperBound..<close.lowerBound]
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .replacingOccurrences(of: "&amp;", with: "&")
                .replacingOccurrences(of: "&apos;", with: "'")
                .replacingOccurrences(of: "&quot;", with: "\"")
            return value.isEmpty ? nil : value
        }
        return (field("Series"), field("Number"))
    }

    private static func slug(_ title: String) -> String {
        var out = ""
        for character in title.lowercased() {
            if character.isASCII && (character.isLetter || character.isNumber) {
                out.append(character)
            } else if !out.isEmpty && !out.hasSuffix("_") {
                out.append("_")
            }
        }
        while out.hasSuffix("_") {
            out.removeLast()
        }
        // titles in other scripts get a short hash instead
        if out.count < 2 {
            let digest = SHA256.hash(data: Data(title.utf8))
            return digest.prefix(6).map { String(format: "%02x", $0) }.joined()
        }
        return String(out.prefix(48))
    }

    // import

    struct Imported: Identifiable {
        let mangaID: String
        let title: String
        var chapters: Int
        var id: String { mangaID }
    }

    struct ImportResult {
        var series: [Imported] = []
        var failed: [(name: String, error: String)] = []
    }

    enum LocalError: LocalizedError {
        case message(String)

        var errorDescription: String? {
            switch self {
            case .message(let text): return text
            }
        }
    }

    // `title` puts every file into that series, otherwise each file's name or ComicInfo.xml decides
    static func importFiles(_ files: [URL], title: String?) -> ImportResult {
        var result = ImportResult()
        for file in files {
            let name = file.lastPathComponent
            let scoped = file.startAccessingSecurityScopedResource()
            defer {
                if scoped {
                    file.stopAccessingSecurityScopedResource()
                }
            }
            do {
                let (mangaID, seriesTitle) = try importOne(file, title: title)
                AppLog.info("imported \(name) into \(mangaID)")
                if let index = result.series.firstIndex(where: { $0.mangaID == mangaID }) {
                    result.series[index].chapters += 1
                } else {
                    result.series.append(Imported(mangaID: mangaID, title: seriesTitle, chapters: 1))
                }
            } catch {
                let message = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
                AppLog.warn("import of \(name) failed: \(message)")
                result.failed.append((name, message))
            }
        }
        return result
    }

    private static func importOne(_ file: URL, title: String?) throws -> (String, String) {
        let data = try Data(contentsOf: file, options: .alwaysMapped)
        let archive: ZipArchive
        do {
            archive = try ZipArchive(data: data)
        } catch {
            throw LocalError.message(tr("Not a CBZ or ZIP file."))
        }

        var images: [ZipArchive.Entry] = []
        var info = ""
        for entry in archive.entries where !entry.isDirectory {
            let lower = entry.name.lowercased()
            // mac archives carry hidden copies of every file
            let fileName = lower.split(separator: "/").last.map(String.init) ?? lower
            if lower.contains("__macosx/") || fileName.hasPrefix(".") {
                continue
            }
            if lower.hasSuffix("comicinfo.xml") {
                if let bytes = try? archive.extract(entry) {
                    info = String(decoding: bytes, as: UTF8.self)
                }
                continue
            }
            let ext = (fileName as NSString).pathExtension
            if imageExtensions.contains(ext) {
                images.append(entry)
            }
        }
        guard !images.isEmpty else {
            throw LocalError.message(tr("No pictures in this file."))
        }
        images.sort { naturalLess($0.name, $1.name) }

        let guessed = guess(file.lastPathComponent)
        let fromInfo = comicInfo(info)
        let picked = title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let seriesTitle = !picked.isEmpty ? picked : (fromInfo.series ?? guessed.series)
        var chapterName = guessed.chapter
        var number = guessed.number
        if let text = fromInfo.number, let value = Double(text) {
            chapterName = "Chapter \(text)"
            number = value
        }

        let mangaID = prefix + slug(seriesTitle)
        var series = load(mangaID) ?? LocalSeries(id: mangaID, title: seriesTitle, chapters: [])
        // the same chapter imported again replaces the old copy
        let chapterID = "\(mangaID)-\(slug(chapterName))"
        let chapterFolder = folder(mangaID).appendingPathComponent(String(chapterID.dropFirst(prefix.count)), isDirectory: true)
        let manager = FileManager.default
        try? manager.removeItem(at: chapterFolder)
        try manager.createDirectory(at: chapterFolder, withIntermediateDirectories: true)

        var pages: [String] = []
        for (index, entry) in images.enumerated() {
            let ext = (entry.name as NSString).pathExtension.lowercased()
            let page = String(format: "%04d.%@", index + 1, ext.isEmpty ? "jpg" : ext)
            let bytes = try archive.extract(entry)
            try bytes.write(to: chapterFolder.appendingPathComponent(page), options: .atomic)
            pages.append(page)
        }

        series.chapters.removeAll { $0.id == chapterID }
        series.chapters.append(LocalChapter(
            id: chapterID,
            name: chapterName,
            number: number,
            pages: pages,
            addedAt: Int64(Date().timeIntervalSince1970)
        ))
        try save(series)
        return (mangaID, series.title)
    }
}

// reads zip files: stored and deflated entries, which is what comic archives use
struct ZipArchive {
    struct Entry {
        let name: String
        let method: Int
        let flags: Int
        let compressedSize: Int
        let size: Int
        let localOffset: Int

        var isDirectory: Bool {
            name.hasSuffix("/")
        }
    }

    enum ZipError: Error {
        case notZip
        case unsupported
        case damaged
    }

    let data: Data
    let entries: [Entry]

    init(data: Data) throws {
        self.data = data
        let count = data.count
        guard count >= 22 else { throw ZipError.notZip }

        // the end of central directory record sits in the last 64 KB
        var end = -1
        var position = count - 22
        let lowest = max(0, count - 22 - 65_535)
        while position >= lowest {
            if Self.u32(data, position) == 0x0605_4b50 {
                end = position
                break
            }
            position -= 1
        }
        guard end >= 0 else { throw ZipError.notZip }

        let total = Self.u16(data, end + 10)
        let directorySize = Self.u32(data, end + 12)
        let directoryOffset = Self.u32(data, end + 16)
        if total == 0xFFFF || directoryOffset == 0xFFFF_FFFF {
            throw ZipError.unsupported
        }
        guard directoryOffset + directorySize <= count else { throw ZipError.damaged }

        var list: [Entry] = []
        var at = directoryOffset
        for _ in 0..<total {
            guard at + 46 <= count, Self.u32(data, at) == 0x0201_4b50 else { throw ZipError.damaged }
            let flags = Self.u16(data, at + 8)
            let method = Self.u16(data, at + 10)
            let compressed = Self.u32(data, at + 20)
            let size = Self.u32(data, at + 24)
            let nameLength = Self.u16(data, at + 28)
            let extraLength = Self.u16(data, at + 30)
            let commentLength = Self.u16(data, at + 32)
            let offset = Self.u32(data, at + 42)
            guard at + 46 + nameLength <= count else { throw ZipError.damaged }
            let start = data.startIndex + at + 46
            let nameBytes = data[start..<(start + nameLength)]
            // bit 11 means utf-8, older tools wrote their own code page
            let name = flags & 0x800 != 0
                ? String(decoding: nameBytes, as: UTF8.self)
                : (String(data: nameBytes, encoding: .utf8) ?? String(data: nameBytes, encoding: .isoLatin1) ?? "")
            list.append(Entry(name: name, method: method, flags: flags, compressedSize: compressed, size: size, localOffset: offset))
            at += 46 + nameLength + extraLength + commentLength
        }
        entries = list
    }

    func extract(_ entry: Entry) throws -> Data {
        // encrypted entries can't be read
        guard entry.flags & 0x1 == 0 else { throw ZipError.unsupported }
        let header = entry.localOffset
        guard header + 30 <= data.count, Self.u32(data, header) == 0x0403_4b50 else { throw ZipError.damaged }
        let nameLength = Self.u16(data, header + 26)
        let extraLength = Self.u16(data, header + 28)
        let start = header + 30 + nameLength + extraLength
        guard start + entry.compressedSize <= data.count else { throw ZipError.damaged }
        let from = data.startIndex + start
        let body = data.subdata(in: from..<(from + entry.compressedSize))
        switch entry.method {
        case 0:
            return body
        case 8:
            // raw deflate, which is what apple calls zlib here
            let inflated = try (body as NSData).decompressed(using: .zlib)
            return inflated as Data
        default:
            throw ZipError.unsupported
        }
    }

    private static func u16(_ data: Data, _ at: Int) -> Int {
        let index = data.startIndex + at
        return Int(data[index]) | Int(data[index + 1]) << 8
    }

    private static func u32(_ data: Data, _ at: Int) -> Int {
        u16(data, at) | u16(data, at + 2) << 16
    }
}
