import Foundation

// the compact binary format sources and the app pass their values in (postcard):
// unsigned numbers are varints, signed ones zigzag varints, floats little endian,
// strings and lists start with their length, options with a 0 or 1 byte, enums with their index

enum PostcardError: Error {
    case truncated
}

struct PostcardWriter {
    var bytes: [UInt8] = []

    mutating func varint(_ value: UInt64) {
        var value = value
        repeat {
            let byte = UInt8(value & 0x7f)
            value >>= 7
            bytes.append(value == 0 ? byte : byte | 0x80)
        } while value != 0
    }

    mutating func i32(_ value: Int32) {
        varint(UInt64(UInt32(bitPattern: (value << 1) ^ (value >> 31))))
    }

    mutating func i64(_ value: Int64) {
        varint(UInt64(bitPattern: (value << 1) ^ (value >> 63)))
    }

    mutating func bool(_ value: Bool) {
        bytes.append(value ? 1 : 0)
    }

    mutating func f32(_ value: Float) {
        withUnsafeBytes(of: value.bitPattern.littleEndian) { bytes.append(contentsOf: $0) }
    }

    mutating func string(_ value: String) {
        let utf8 = Array(value.utf8)
        varint(UInt64(utf8.count))
        bytes.append(contentsOf: utf8)
    }

    mutating func strings(_ values: [String]) {
        varint(UInt64(values.count))
        values.forEach { string($0) }
    }

    mutating func option<T>(_ value: T?, _ write: (inout PostcardWriter, T) -> Void) {
        guard let value else {
            bytes.append(0)
            return
        }
        bytes.append(1)
        write(&self, value)
    }
}

// four little endian bytes as one number
func littleEndian32<C: Collection>(_ bytes: C, _ offset: Int) -> UInt32 where C.Element == UInt8, C.Index == Int {
    var value: UInt32 = 0
    for index in 0..<4 {
        let byte = UInt32(bytes[bytes.startIndex + offset + index])
        value |= byte << UInt32(8 * index)
    }
    return value
}

struct PostcardReader {
    let bytes: [UInt8]
    var at = 0

    init(_ bytes: [UInt8]) {
        self.bytes = bytes
    }

    mutating func byte() throws -> UInt8 {
        guard at < bytes.count else { throw PostcardError.truncated }
        defer { at += 1 }
        return bytes[at]
    }

    mutating func varint() throws -> UInt64 {
        var value: UInt64 = 0
        var shift: UInt64 = 0
        while shift < 70 {
            let byte = try byte()
            value |= UInt64(byte & 0x7f) << shift
            if byte & 0x80 == 0 {
                return value
            }
            shift += 7
        }
        throw PostcardError.truncated
    }

    mutating func i32() throws -> Int32 {
        let raw = UInt32(truncatingIfNeeded: try varint())
        return Int32(bitPattern: raw >> 1) ^ -Int32(bitPattern: raw & 1)
    }

    mutating func i64() throws -> Int64 {
        let raw = try varint()
        return Int64(bitPattern: raw >> 1) ^ -Int64(bitPattern: raw & 1)
    }

    mutating func bool() throws -> Bool {
        try byte() != 0
    }

    mutating func f32() throws -> Float {
        guard at + 4 <= bytes.count else { throw PostcardError.truncated }
        let raw = littleEndian32(bytes, at)
        at += 4
        return Float(bitPattern: raw)
    }

    mutating func string() throws -> String {
        let count = Int(try varint())
        guard count >= 0, at + count <= bytes.count else { throw PostcardError.truncated }
        defer { at += count }
        return String(decoding: bytes[at..<(at + count)], as: UTF8.self)
    }

    mutating func option<T>(_ read: (inout PostcardReader) throws -> T) throws -> T? {
        switch try byte() {
        case 0: return nil
        case 1: return try read(&self)
        default: throw PostcardError.truncated
        }
    }

    mutating func list<T>(_ read: (inout PostcardReader) throws -> T) throws -> [T] {
        let count = Int(try varint())
        var items: [T] = []
        items.reserveCapacity(min(count, 4096))
        for _ in 0..<count {
            items.append(try read(&self))
        }
        return items
    }

    mutating func optionalString() throws -> String? {
        try option { try $0.string() }
    }

    mutating func optionalStrings() throws -> [String]? {
        try option { try $0.list { try $0.string() } }
    }
}

// the values sources work with

struct SourceManga: Codable, Hashable, Sendable {
    var key: String
    var title: String
    var cover: String?
    var artists: [String]?
    var authors: [String]?
    var description: String?
    var url: String?
    var tags: [String]?
    // unknown, ongoing, completed, cancelled, hiatus
    var status: UInt8 = 0
    // unknown, safe, suggestive, nsfw
    var contentRating: UInt8 = 0
    var viewer: UInt8 = 0
    var updateStrategy: UInt8 = 0
    var nextUpdateTime: Int64?
    var chapters: [SourceChapter]?

    enum CodingKeys: String, CodingKey {
        case key, title, cover, artists, authors, description, url, tags, status, contentRating, viewer, updateStrategy, nextUpdateTime
    }

    func write(_ w: inout PostcardWriter) {
        w.string(key)
        w.string(title)
        w.option(cover) { $0.string($1) }
        w.option(artists) { $0.strings($1) }
        w.option(authors) { $0.strings($1) }
        w.option(description) { $0.string($1) }
        w.option(url) { $0.string($1) }
        w.option(tags) { $0.strings($1) }
        w.varint(UInt64(status))
        w.varint(UInt64(contentRating))
        w.varint(UInt64(viewer))
        w.varint(UInt64(updateStrategy))
        w.option(nextUpdateTime) { $0.i64($1) }
        w.option(chapters) { writer, list in
            writer.varint(UInt64(list.count))
            list.forEach { $0.write(&writer) }
        }
    }

    var encoded: [UInt8] {
        var w = PostcardWriter()
        write(&w)
        return w.bytes
    }

    static func read(_ r: inout PostcardReader) throws -> SourceManga {
        SourceManga(
            key: try r.string(),
            title: try r.string(),
            cover: try r.optionalString(),
            artists: try r.optionalStrings(),
            authors: try r.optionalStrings(),
            description: try r.optionalString(),
            url: try r.optionalString(),
            tags: try r.optionalStrings(),
            status: UInt8(truncatingIfNeeded: try r.varint()),
            contentRating: UInt8(truncatingIfNeeded: try r.varint()),
            viewer: UInt8(truncatingIfNeeded: try r.varint()),
            updateStrategy: UInt8(truncatingIfNeeded: try r.varint()),
            nextUpdateTime: try r.option { try $0.i64() },
            chapters: try r.option { try $0.list { try SourceChapter.read(&$0) } }
        )
    }
}

struct SourceChapter: Codable, Hashable, Sendable {
    var key: String
    var title: String?
    var chapterNumber: Float?
    var volumeNumber: Float?
    var dateUploaded: Int64?
    var scanlators: [String]?
    var url: String?
    var language: String?
    var thumbnail: String?
    var locked = false

    func write(_ w: inout PostcardWriter) {
        w.string(key)
        w.option(title) { $0.string($1) }
        w.option(chapterNumber) { $0.f32($1) }
        w.option(volumeNumber) { $0.f32($1) }
        w.option(dateUploaded) { $0.i64($1) }
        w.option(scanlators) { $0.strings($1) }
        w.option(url) { $0.string($1) }
        w.option(language) { $0.string($1) }
        w.option(thumbnail) { $0.string($1) }
        w.bool(locked)
    }

    var encoded: [UInt8] {
        var w = PostcardWriter()
        write(&w)
        return w.bytes
    }

    static func read(_ r: inout PostcardReader) throws -> SourceChapter {
        SourceChapter(
            key: try r.string(),
            title: try r.optionalString(),
            chapterNumber: try r.option { try $0.f32() },
            volumeNumber: try r.option { try $0.f32() },
            dateUploaded: try r.option { try $0.i64() },
            scanlators: try r.optionalStrings(),
            url: try r.optionalString(),
            language: try r.optionalString(),
            thumbnail: try r.optionalString(),
            locked: try r.bool()
        )
    }
}

struct SourceMangaPage {
    var entries: [SourceManga]
    var hasNextPage: Bool

    static func read(_ r: inout PostcardReader) throws -> SourceMangaPage {
        SourceMangaPage(entries: try r.list { try SourceManga.read(&$0) }, hasNextPage: try r.bool())
    }
}

enum SourcePageContent {
    case url(String, [String: String]?)
    case text(String)
    case image(Int32)
    case zip(String, String)
}

struct SourcePage {
    var content: SourcePageContent

    static func read(_ r: inout PostcardReader) throws -> SourcePage {
        let content: SourcePageContent
        switch try r.varint() {
        case 0:
            let url = try r.string()
            let context: [(String, String)]? = try r.option { try $0.list { (try $0.string(), try $0.string()) } }
            content = .url(url, context.map { Dictionary($0, uniquingKeysWith: { _, last in last }) })
        case 1: content = .text(try r.string())
        case 2: content = .image(try r.i32())
        case 3: content = .zip(try r.string(), try r.string())
        default: throw PostcardError.truncated
        }
        _ = try r.optionalString()
        _ = try r.bool()
        _ = try r.optionalString()
        return SourcePage(content: content)
    }
}

struct SourceListing: Codable, Hashable, Sendable {
    var id: String
    var name: String
    var kind: UInt8 = 0

    var encoded: [UInt8] {
        var w = PostcardWriter()
        w.string(id)
        w.string(name)
        w.varint(UInt64(kind))
        return w.bytes
    }
}
