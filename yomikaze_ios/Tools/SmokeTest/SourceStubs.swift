import Foundation

// the smoke test builds the weebcentral client without the source runtime (it needs packages),
// these stand in for the parts the client asks about
enum SourceManager {
    static func isSource(_ id: String) -> Bool { false }
    static func coverURL(_ mangaID: String) -> URL { URL(string: "https://source.invalid/cover")! }
    static func seriesURL(_ mangaID: String) -> URL? { nil }
    static func detail(_ mangaID: String) async throws -> MangaDetail { throw URLError(.unsupportedURL) }
    static func chapters(_ mangaID: String) async throws -> [Chapter] { [] }
    static func pages(_ chapterID: String) async throws -> [URL] { [] }
}
