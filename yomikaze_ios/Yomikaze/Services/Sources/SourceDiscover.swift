import Foundation

// the categories search shows for a source: rows like popular, latest and new made from the
// source's own sort filter and listings, and genre tiles from its genre filter.
// a filter value goes to the source in the same postcard form the sources expect.

enum SourceFilterValue: Hashable, Sendable {
    case sort(id: String, index: Int32)
    case select(id: String, value: String)
    case multiSelect(id: String, included: [String])

    static func encode(_ filters: [SourceFilterValue]) -> [UInt8] {
        var w = PostcardWriter()
        w.varint(UInt64(filters.count))
        for filter in filters {
            switch filter {
            case let .sort(id, index):
                w.varint(1)
                w.string(id)
                w.i32(index)
                w.bool(false)
            case let .select(id, value):
                w.varint(3)
                w.string(id)
                w.string(value)
            case let .multiSelect(id, included):
                w.varint(4)
                w.string(id)
                w.strings(included)
                w.strings([])
            }
        }
        return w.bytes
    }
}

// what one row or tile lists
enum SourcePick: Hashable, Sendable {
    // the source's own catalog, what it lists without a search
    case catalog
    case listing(SourceListing)
    case filtered(SourceFilterValue)
}

struct SourceShelf: Hashable, Identifiable, Sendable {
    // english and translated where shown; listings keep the source's own name
    var title: String
    var translate: Bool
    var icon: String
    var pick: SourcePick

    var id: SourcePick { pick }
    var shownTitle: String { translate ? tr(title) : title }
}

struct SourceGenre: Hashable, Identifiable, Sendable {
    var name: String
    var pick: SourcePick

    var id: String { name }
}

enum SourceDiscover {
    // the genres yomikaze shows, in this order, when the source has them
    static let genreNames = Genre.all.map(\.name)

    private static func simple(_ text: String) -> String {
        String(text.lowercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.map(Character.init))
    }

    private static func filters(_ source: InstalledSource) -> [[String: Any]] {
        let url = SourceManager.directory(for: source.id).appendingPathComponent("filters.json")
        guard let data = try? Data(contentsOf: url),
              let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]
        else { return [] }
        return list
    }

    // a filter without an id is known by its title, or else its type
    private static func filterID(_ filter: [String: Any]) -> String {
        (filter["id"] as? String) ?? (filter["title"] as? String) ?? (filter["type"] as? String) ?? ""
    }

    private static func strings(_ value: Any?) -> [String] {
        (value as? [Any])?.map { ($0 as? String) ?? "" } ?? []
    }

    static func shelves(_ source: InstalledSource) -> [SourceShelf] {
        var found = [SourceShelf(title: "Popular", translate: true, icon: "star.fill", pick: .catalog)]
        let list = filters(source)
        if let sort = list.first(where: { ($0["type"] as? String) == "sort" }) {
            let id = filterID(sort)
            let options = strings(sort["options"]).map { $0.lowercased() }
            let wanted: [(String, String, [String], [String])] = [
                ("Popular", "star.fill", ["popular", "views", "viewed", "trending"], []),
                ("Latest updates", "clock.fill", ["update", "latest"], []),
                ("New", "sparkles", ["added", "newest", "new", "recent", "created", "release"], ["update"]),
                ("Top rated", "trophy.fill", ["rating", "rated", "score"], []),
            ]
            for (title, icon, words, not) in wanted {
                guard let index = options.firstIndex(where: { option in
                    words.contains { option.contains($0) } && !not.contains { option.contains($0) }
                }) else { continue }
                let shelf = SourceShelf(title: title, translate: true, icon: icon, pick: .filtered(.sort(id: id, index: Int32(index))))
                if title == "Popular" {
                    found[0] = shelf
                } else {
                    found.append(shelf)
                }
            }
        }
        // the source's own lists, like hot updates
        for listing in source.listings.prefix(3) {
            found.insert(SourceShelf(title: listing.name, translate: false, icon: "flame.fill", pick: .listing(listing)), at: min(1, found.count))
        }
        return found
    }

    static func genres(_ source: InstalledSource) -> [SourceGenre] {
        let list = filters(source)
        guard let filter = list.first(where: { f in
            (f["isGenre"] as? Bool) == true || (filterID(f).lowercased().hasPrefix("genre") && (f["type"] as? String) != "sort")
        }) else { return [] }
        let kind = filter["type"] as? String ?? ""
        guard kind == "multi-select" || kind == "select" else { return [] }
        let id = filterID(filter)
        let options = strings(filter["options"])
        let ids = strings(filter["ids"])
        return genreNames.compactMap { name in
            guard let index = options.firstIndex(where: { simple($0) == simple(name) }) else { return nil }
            let value = ids.indices.contains(index) && !ids[index].isEmpty ? ids[index] : options[index]
            let pick: SourceFilterValue = kind == "select" ? .select(id: id, value: value) : .multiSelect(id: id, included: [value])
            return SourceGenre(name: name, pick: .filtered(pick))
        }
    }
}

extension SourceManager {
    // one row or tile of the search page: the catalog, a listing, or a sort or genre filter
    static func browse(source id: String, pick: SourcePick, page: Int) async throws -> ResultPage {
        switch pick {
        case .catalog:
            return try await search(source: id, query: nil, page: page)
        case let .listing(listing):
            return try await self.listing(source: id, listing: listing, page: page)
        case let .filtered(filter):
            return try await filtered(source: id, filters: SourceFilterValue.encode([filter]), page: page)
        }
    }
}
