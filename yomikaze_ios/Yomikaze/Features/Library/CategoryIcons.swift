import SwiftUI

// yomikaze's own set of category icons and colors. the ids are the same in the windows app,
// so a backup brings the icons along to the other device.

struct CategoryIcon: Hashable, Identifiable {
    let id: String
    let symbol: String
}

struct CategoryIconGroup: Identifiable {
    let title: String
    let icons: [CategoryIcon]

    var id: String { title }
}

enum CategoryIconPack {
    static let fallback = CategoryIcon(id: "folder", symbol: "folder.fill")

    static let groups: [CategoryIconGroup] = [
        CategoryIconGroup(title: "Reading", icons: [
            fallback,
            CategoryIcon(id: "book", symbol: "book.fill"),
            CategoryIcon(id: "books", symbol: "books.vertical.fill"),
            CategoryIcon(id: "bookmark", symbol: "bookmark.fill"),
            CategoryIcon(id: "clock", symbol: "clock.fill"),
            CategoryIcon(id: "hourglass", symbol: "hourglass"),
            CategoryIcon(id: "pause", symbol: "pause.circle.fill"),
            CategoryIcon(id: "check", symbol: "checkmark.seal.fill"),
            CategoryIcon(id: "lock", symbol: "lock.fill"),
            CategoryIcon(id: "gift", symbol: "gift.fill"),
        ]),
        CategoryIconGroup(title: "Mood", icons: [
            CategoryIcon(id: "star", symbol: "star.fill"),
            CategoryIcon(id: "heart", symbol: "heart.fill"),
            CategoryIcon(id: "flame", symbol: "flame.fill"),
            CategoryIcon(id: "bolt", symbol: "bolt.fill"),
            CategoryIcon(id: "sparkles", symbol: "sparkles"),
            CategoryIcon(id: "crown", symbol: "crown.fill"),
            CategoryIcon(id: "trophy", symbol: "trophy.fill"),
            CategoryIcon(id: "diamond", symbol: "diamond.fill"),
            CategoryIcon(id: "smile", symbol: "face.smiling.inverse"),
            CategoryIcon(id: "mask", symbol: "theatermasks.fill"),
        ]),
        CategoryIconGroup(title: "Stories", icons: [
            CategoryIcon(id: "fist", symbol: "figure.martial.arts"),
            CategoryIcon(id: "shield", symbol: "shield.fill"),
            CategoryIcon(id: "wand", symbol: "wand.and.stars"),
            CategoryIcon(id: "eye", symbol: "eye.fill"),
            CategoryIcon(id: "brain", symbol: "brain.head.profile"),
            CategoryIcon(id: "atom", symbol: "atom"),
            CategoryIcon(id: "globe", symbol: "globe.asia.australia.fill"),
            CategoryIcon(id: "map", symbol: "map.fill"),
            CategoryIcon(id: "school", symbol: "graduationcap.fill"),
            CategoryIcon(id: "temple", symbol: "building.columns.fill"),
            CategoryIcon(id: "run", symbol: "figure.run"),
            CategoryIcon(id: "game", symbol: "gamecontroller.fill"),
            CategoryIcon(id: "music", symbol: "music.note"),
            CategoryIcon(id: "palette", symbol: "paintpalette.fill"),
            CategoryIcon(id: "coffee", symbol: "cup.and.saucer.fill"),
            CategoryIcon(id: "plane", symbol: "airplane"),
        ]),
        CategoryIconGroup(title: "Nature", icons: [
            CategoryIcon(id: "moon", symbol: "moon.stars.fill"),
            CategoryIcon(id: "sun", symbol: "sun.max.fill"),
            CategoryIcon(id: "rain", symbol: "cloud.rain.fill"),
            CategoryIcon(id: "snow", symbol: "snowflake"),
            CategoryIcon(id: "drop", symbol: "drop.fill"),
            CategoryIcon(id: "leaf", symbol: "leaf.fill"),
            CategoryIcon(id: "tree", symbol: "tree.fill"),
            CategoryIcon(id: "paw", symbol: "pawprint.fill"),
            CategoryIcon(id: "cat", symbol: "cat.fill"),
            CategoryIcon(id: "dog", symbol: "dog.fill"),
            CategoryIcon(id: "fish", symbol: "fish.fill"),
            CategoryIcon(id: "bird", symbol: "bird.fill"),
        ]),
    ]

    static let colors: [(id: String, color: Color)] = [
        ("accent", .accentColor),
        ("red", Color(red: 1.0, green: 0.27, blue: 0.23)),
        ("orange", Color(red: 1.0, green: 0.58, blue: 0.0)),
        ("yellow", Color(red: 1.0, green: 0.8, blue: 0.0)),
        ("green", Color(red: 0.2, green: 0.78, blue: 0.35)),
        ("teal", Color(red: 0.19, green: 0.69, blue: 0.78)),
        ("blue", Color(red: 0.04, green: 0.52, blue: 1.0)),
        ("purple", Color(red: 0.69, green: 0.32, blue: 0.87)),
        ("pink", Color(red: 1.0, green: 0.22, blue: 0.37)),
        ("gray", Color(red: 0.56, green: 0.56, blue: 0.58)),
    ]

    private static let all: [String: CategoryIcon] = Dictionary(
        groups.flatMap(\.icons).map { ($0.id, $0) },
        uniquingKeysWith: { first, _ in first }
    )

    static func icon(_ id: String) -> CategoryIcon {
        all[id] ?? fallback
    }

    static func color(_ id: String) -> Color {
        colors.first { $0.id == id }?.color ?? .accentColor
    }
}

// a category's look, kept as "name<tab>icon<tab>color" lines next to the category names
struct CategoryStyle: Hashable {
    var icon = CategoryIconPack.fallback.id
    var color = "accent"

    var symbol: String { CategoryIconPack.icon(icon).symbol }
    var tint: Color { CategoryIconPack.color(color) }

    // "icon|color", how backups carry it
    var packed: String { "\(icon)|\(color)" }

    init(icon: String = CategoryIconPack.fallback.id, color: String = "accent") {
        self.icon = icon
        self.color = color
    }

    init(packed: String) {
        let parts = packed.split(separator: "|", omittingEmptySubsequences: false).map(String.init)
        icon = parts.first.flatMap { $0.isEmpty ? nil : $0 } ?? CategoryIconPack.fallback.id
        color = parts.count > 1 && !parts[1].isEmpty ? parts[1] : "accent"
    }

    static func load(_ raw: String) -> [String: CategoryStyle] {
        var styles: [String: CategoryStyle] = [:]
        for line in raw.split(separator: "\n") {
            let parts = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
            guard parts.count >= 3, !parts[0].isEmpty else { continue }
            styles[parts[0]] = CategoryStyle(icon: parts[1], color: parts[2])
        }
        return styles
    }

    static func save(_ styles: [String: CategoryStyle]) -> String {
        styles.keys.sorted().map { name in
            let style = styles[name]!
            return "\(name)\t\(style.icon)\t\(style.color)"
        }.joined(separator: "\n")
    }
}

// making a category, or changing how one looks: a name, an icon from the pack and a color
struct CategoryEditor: View {
    // nil makes a new category
    let editing: String?
    let start: CategoryStyle
    let taken: [String]
    let onSave: (String, CategoryStyle) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var style = CategoryStyle()
    @FocusState private var nameFocused: Bool

    private let columns = [GridItem(.adaptive(minimum: 50, maximum: 64), spacing: 10)]

    private var trimmed: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var nameTaken: Bool {
        editing == nil && taken.contains { $0.caseInsensitiveCompare(trimmed) == .orderedSame }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    preview
                        .frame(maxWidth: .infinity)
                        .padding(.top, 6)

                    if editing == nil {
                        VStack(alignment: .leading, spacing: 6) {
                            TextField(tr("Name"), text: $name)
                                .focused($nameFocused)
                                .submitLabel(.done)
                                .padding(.horizontal, 16)
                                .frame(height: 48)
                                .background(.quaternary.opacity(0.7), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            Text(nameTaken ? tr("You already have a category with this name.") : tr("For example Reading, Finished or Later."))
                                .font(.footnote)
                                .foregroundStyle(nameTaken ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                        }
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        Text(tr("Color"))
                            .font(.headline)
                        ScrollView(.horizontal) {
                            HStack(spacing: 10) {
                                ForEach(CategoryIconPack.colors, id: \.id) { option in
                                    Button {
                                        style.color = option.id
                                    } label: {
                                        Circle()
                                            .fill(option.color.gradient)
                                            .frame(width: 34, height: 34)
                                            .overlay {
                                                if style.color == option.id {
                                                    Image(systemName: "checkmark")
                                                        .font(.footnote.weight(.bold))
                                                        .foregroundStyle(.white)
                                                }
                                            }
                                            .padding(3)
                                            .overlay(Circle().stroke(style.color == option.id ? option.color : .clear, lineWidth: 2))
                                    }
                                    .buttonStyle(.plain)
                                    .accessibilityLabel(tr(option.id.capitalized))
                                }
                            }
                            .padding(.vertical, 2)
                        }
                        .scrollIndicators(.hidden)
                    }

                    ForEach(CategoryIconPack.groups) { group in
                        VStack(alignment: .leading, spacing: 10) {
                            Text(tr(group.title))
                                .font(.headline)
                            LazyVGrid(columns: columns, spacing: 10) {
                                ForEach(group.icons) { icon in
                                    iconCell(icon)
                                }
                            }
                        }
                    }
                }
                .padding(20)
            }
            .navigationTitle(editing == nil ? tr("New category") : tr("Category icon"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("Cancel")) {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(editing == nil ? tr("Add") : tr("Save")) {
                        onSave(editing ?? trimmed, style)
                        dismiss()
                    }
                    .disabled(editing == nil && (trimmed.isEmpty || nameTaken))
                }
            }
            .onAppear {
                style = start
                if editing == nil {
                    nameFocused = true
                }
            }
        }
        .presentationDetents([.large])
    }

    // the chip as it will look in the library
    private var preview: some View {
        VStack(spacing: 12) {
            Image(systemName: style.symbol)
                .font(.system(size: 34, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 76, height: 76)
                .background(style.tint.gradient, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                .shadow(color: style.tint.opacity(0.4), radius: 12, y: 6)
            HStack(spacing: 6) {
                Image(systemName: style.symbol)
                    .foregroundStyle(style.tint)
                Text(editing ?? (trimmed.isEmpty ? tr("Name") : trimmed))
                    .lineLimit(1)
            }
            .font(.subheadline.weight(.semibold))
            .padding(.horizontal, 14)
            .frame(height: 36)
            .background(.quaternary, in: Capsule())
        }
    }

    private func iconCell(_ icon: CategoryIcon) -> some View {
        let selected = style.icon == icon.id
        return Button {
            style.icon = icon.id
        } label: {
            Image(systemName: icon.symbol)
                .font(.system(size: 20, weight: .semibold))
                .foregroundStyle(selected ? AnyShapeStyle(.white) : AnyShapeStyle(style.tint))
                .frame(maxWidth: .infinity)
                .frame(height: 50)
                .background(
                    selected ? AnyShapeStyle(style.tint.gradient) : AnyShapeStyle(style.tint.opacity(0.14)),
                    in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                )
                .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(icon.id)
    }
}

// what the category editor sheet opens for: a new category (no name) or an existing one
struct CategoryEditTarget: Identifiable {
    let name: String?
    let style: CategoryStyle

    var id: String { name ?? "\u{0}new" }
}
