import SwiftUI

struct Genre: Identifiable, Hashable {
    let name: String
    let icon: String

    var id: String { name }

    static let all: [Genre] = [
        Genre(name: "Action", icon: "flame.fill"),
        Genre(name: "Adventure", icon: "map.fill"),
        Genre(name: "Comedy", icon: "face.smiling.inverse"),
        Genre(name: "Drama", icon: "theatermasks.fill"),
        Genre(name: "Fantasy", icon: "wand.and.stars"),
        Genre(name: "Historical", icon: "building.columns.fill"),
        Genre(name: "Horror", icon: "moon.haze.fill"),
        Genre(name: "Isekai", icon: "globe.asia.australia.fill"),
        Genre(name: "Martial Arts", icon: "figure.martial.arts"),
        Genre(name: "Mecha", icon: "gearshape.2.fill"),
        Genre(name: "Mystery", icon: "magnifyingglass"),
        Genre(name: "Psychological", icon: "brain.head.profile"),
        Genre(name: "Romance", icon: "heart.fill"),
        Genre(name: "School Life", icon: "graduationcap.fill"),
        Genre(name: "Sci-fi", icon: "atom"),
        Genre(name: "Seinen", icon: "person.fill"),
        Genre(name: "Shoujo", icon: "sparkles"),
        Genre(name: "Shounen", icon: "bolt.fill"),
        Genre(name: "Slice of Life", icon: "cup.and.saucer.fill"),
        Genre(name: "Sports", icon: "figure.run"),
        Genre(name: "Supernatural", icon: "eye.fill"),
        Genre(name: "Tragedy", icon: "cloud.rain.fill"),
    ]
}

// search looks through every installed source at once, results grouped by source
struct SearchView: View {
    private struct SourceGroup: Identifiable {
        let source: InstalledSource
        var items: [MangaSummary] = []
        var error: String?
        var done = false

        var id: String { source.id }
    }

    @Environment(AppRouter.self) private var router
    @AppStorage(SettingsKey.recentSearches) private var recentRaw = ""

    @State private var query = ""
    @Namespace private var zoomNamespace
    @FocusState private var fieldFocused: Bool
    @State private var groups: [SourceGroup] = []
    @State private var sources = SourceManager.installed
    // the source the categories come from when several are installed
    @AppStorage("discoverSource") private var discoverID = ""
    @State private var shelves: [SourceShelf] = []
    @State private var genres: [SourceGenre] = []
    @State private var rows: [SourcePick: [MangaSummary]] = [:]
    @State private var rowsFailed: Set<SourcePick> = []
    @State private var rowsSource = ""
    // the search whose results are on screen, so returning to the tab doesn't run it again
    @State private var searchedKey = ""

    private let network = NetworkMonitor.shared

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // changing any part of this restarts the search
    private var searchKey: String {
        "\(trimmedQuery)|\(network.isOnline)|\(sources.map(\.id).joined(separator: ","))"
    }

    private var recentSearches: [String] {
        RecentSearches.list(from: recentRaw)
    }

    private var discoverSource: InstalledSource? {
        sources.first { $0.id == discoverID } ?? sources.first
    }

    private var discoverKey: String {
        "\(discoverSource?.id ?? "")|\(network.isOnline)"
    }

    // sources with results first, in the order they're installed
    private var ordered: [SourceGroup] {
        groups.filter { !$0.items.isEmpty } + groups.filter { $0.items.isEmpty }
    }

    var body: some View {
        VStack(spacing: 0) {
            if sources.isEmpty {
                NoSourcesView()
            } else {
                searchField
                    .padding(.horizontal, 20)
                    .padding(.top, 4)
                    .padding(.bottom, 10)

                if trimmedQuery.isEmpty {
                    discover
                } else {
                    resultsList
                }
            }
        }
        .background {
            AmbientBackground()
        }
        .navigationTitle(tr("Search"))
        .toolbar {
            ProfileToolbarItem()
        }
        .navigationDestination(for: MangaSummary.self) { manga in
            MangaDetailView(manga: manga)
                .navigationTransition(.zoom(sourceID: manga.id, in: zoomNamespace))
        }
        .navigationDestination(for: SourceRoute.self) { route in
            SourceCatalogView(route: route)
                .navigationTransition(.zoom(sourceID: route, in: zoomNamespace))
        }
        .environment(\.zoomNamespace, zoomNamespace)
        .task(id: searchKey) {
            await runSearch()
        }
        .task(id: discoverKey) {
            await loadDiscover()
        }
        .onAppear {
            sources = SourceManager.installed
            takeSearchRequest()
        }
        .onChange(of: router.searchRequest) { _, _ in
            takeSearchRequest()
        }
        .onReceive(NotificationCenter.default.publisher(for: SourceManager.changed)) { _ in
            sources = SourceManager.installed
        }
    }

    private func takeSearchRequest() {
        guard let title = router.searchRequest else { return }
        router.searchRequest = nil
        query = title
    }

    private var searchField: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
            TextField(tr("Titles, authors..."), text: $query)
                .focused($fieldFocused)
                .submitLabel(.search)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .onSubmit {
                    RecentSearches.remember(query)
                }
            if !query.isEmpty {
                Button {
                    query = ""
                    fieldFocused = true
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 16)
        .frame(height: 48)
        .glassEffect(.regular.interactive(), in: Capsule())
    }

    @ViewBuilder
    private var resultsList: some View {
        if !network.isOnline {
            ContentUnavailableView {
                Label(tr("You're offline"), systemImage: "wifi.slash")
            } description: {
                Text(tr("Search needs a connection."))
            }
            .frame(maxHeight: .infinity)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 26) {
                    ForEach(ordered) { group in
                        section(group)
                    }
                }
                .padding(.horizontal, 20)
                .padding(.top, 6)
                .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.immediately)
        }
    }

    private func section(_ group: SourceGroup) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                SourceIcon(installedID: group.source.id, size: 26)
                Text(group.source.name)
                    .font(.headline)
                Spacer()
                if !group.done {
                    ProgressView()
                } else if !group.items.isEmpty {
                    NavigationLink(value: SourceRoute(sourceID: group.source.id, query: trimmedQuery)) {
                        Text(tr("See all"))
                            .font(.subheadline.weight(.semibold))
                    }
                    .matchedTransitionSource(id: SourceRoute(sourceID: group.source.id, query: trimmedQuery), in: zoomNamespace)
                }
            }
            if let error = group.error {
                Text(error)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            } else if group.done && group.items.isEmpty {
                Text(tr("No results"))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            } else if !group.items.isEmpty {
                ScrollView(.horizontal) {
                    LazyHStack(alignment: .top, spacing: 14) {
                        ForEach(group.items) { manga in
                            NavigationLink(value: manga) {
                                BrowseCard(manga: manga)
                                    .frame(width: 112)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .scrollIndicators(.hidden)
                .scrollClipDisabled()
            }
        }
    }

    private var discover: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                if !network.isOnline {
                    OfflineBanner(text: tr("You're offline. Search needs a connection."))
                }

                if !recentSearches.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text(tr("Recent"))
                                .font(.title3.weight(.bold))
                            Spacer()
                            Button(tr("Clear")) {
                                recentRaw = ""
                            }
                            .font(.subheadline)
                        }
                        ScrollView(.horizontal) {
                            HStack(spacing: 8) {
                                ForEach(recentSearches, id: \.self) { term in
                                    Button {
                                        query = term
                                    } label: {
                                        Chip(text: term, systemImage: "clock.arrow.circlepath")
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                        .scrollIndicators(.hidden)
                    }
                }

                if sources.count > 1 {
                    sourceSwitcher
                }

                if let source = discoverSource {
                    if let first = shelves.first, let hero = rows[first.pick]?.first {
                        NavigationLink(value: hero) {
                            HeroCard(manga: hero, caption: first.shownTitle.uppercased())
                        }
                        .buttonStyle(.plain)
                    }

                    ForEach(Array(shelves.enumerated()), id: \.element.id) { index, shelf in
                        shelfRow(shelf, source: source, skipFirst: index == 0)
                    }

                    if !genres.isEmpty {
                        VStack(alignment: .leading, spacing: 12) {
                            Label(tr("Genres"), systemImage: "square.grid.2x2.fill")
                                .font(.title3.weight(.bold))
                                .labelStyle(SectionLabelStyle())
                            LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)], spacing: 12) {
                                ForEach(Array(genres.enumerated()), id: \.element.id) { index, genre in
                                    NavigationLink(value: SourceRoute(sourceID: source.id, pick: genre.pick, title: tr(genre.name))) {
                                        GenreTile(
                                            genre: Genre.all.first(where: { $0.name == genre.name }) ?? Genre(name: genre.name, icon: "tag.fill"),
                                            hue: Double(index) / Double(max(genres.count, 1))
                                        )
                                    }
                                    .buttonStyle(.plain)
                                    .matchedTransitionSource(id: SourceRoute(sourceID: source.id, pick: genre.pick, title: tr(genre.name)), in: zoomNamespace)
                                }
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 24)
        }
        .scrollDismissesKeyboard(.immediately)
    }

    private var sourceSwitcher: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(sources) { source in
                    let selected = source.id == discoverSource?.id
                    Button {
                        discoverID = source.id
                    } label: {
                        HStack(spacing: 7) {
                            SourceIcon(installedID: source.id, size: 22)
                            Text(source.name)
                                .font(.subheadline.weight(.semibold))
                                .lineLimit(1)
                        }
                        .foregroundStyle(selected ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                        .padding(.leading, 6)
                        .padding(.trailing, 14)
                        .frame(height: 36)
                        .background(selected ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.thinMaterial), in: Capsule())
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.vertical, 2)
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
    }

    @ViewBuilder
    private func shelfRow(_ shelf: SourceShelf, source: InstalledSource, skipFirst: Bool) -> some View {
        let items = rows[shelf.pick].map { skipFirst ? Array($0.dropFirst()) : $0 }
        if !(rowsFailed.contains(shelf.pick) || items?.isEmpty == true) {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Label(shelf.shownTitle, systemImage: shelf.icon)
                        .font(.title3.weight(.bold))
                        .labelStyle(SectionLabelStyle())
                        .lineLimit(1)
                    Spacer()
                    NavigationLink(value: SourceRoute(sourceID: source.id, pick: shelf.pick, title: shelf.shownTitle)) {
                        Text(tr("See all"))
                            .font(.subheadline.weight(.semibold))
                    }
                    .matchedTransitionSource(id: SourceRoute(sourceID: source.id, pick: shelf.pick, title: shelf.shownTitle), in: zoomNamespace)
                }
                ScrollView(.horizontal) {
                    LazyHStack(alignment: .top, spacing: 14) {
                        if let items {
                            ForEach(items) { manga in
                                NavigationLink(value: manga) {
                                    BrowseCard(manga: manga)
                                        .frame(width: 112)
                                }
                                .buttonStyle(.plain)
                            }
                        } else {
                            // placeholders while the row loads
                            ForEach(0..<5, id: \.self) { _ in
                                RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    .fill(.quaternary.opacity(0.6))
                                    .frame(width: 112, height: 168)
                            }
                        }
                    }
                }
                .scrollIndicators(.hidden)
                .scrollClipDisabled()
            }
        }
    }

    // the rows of the chosen source, all at once
    private func loadDiscover() async {
        guard let source = discoverSource else { return }
        let wantedShelves = SourceDiscover.shelves(source)
        if wantedShelves != shelves || rowsSource != source.id {
            rowsSource = source.id
            shelves = wantedShelves
            rows = [:]
            rowsFailed = []
        }
        genres = SourceDiscover.genres(source)
        guard network.isOnline else { return }
        let missing = shelves.filter { rows[$0.pick] == nil }
        await withTaskGroup(of: (SourcePick, [MangaSummary]?).self) { tasks in
            for shelf in missing {
                tasks.addTask {
                    let page = try? await SourceManager.browse(source: source.id, pick: shelf.pick, page: 1)
                    return (shelf.pick, page?.items)
                }
            }
            for await (pick, items) in tasks {
                if let items {
                    rows[pick] = items
                } else {
                    rowsFailed.insert(pick)
                }
            }
        }
    }

    private func runSearch() async {
        let term = trimmedQuery
        let key = searchKey
        guard !term.isEmpty, network.isOnline, !sources.isEmpty else {
            groups = []
            searchedKey = ""
            return
        }
        if key == searchedKey && !groups.isEmpty {
            return
        }
        // waits for the typing to stop
        try? await Task.sleep(for: .milliseconds(600))
        if Task.isCancelled {
            return
        }
        let list = sources
        groups = list.map { SourceGroup(source: $0) }
        await withTaskGroup(of: (String, [MangaSummary]?, String?).self) { tasks in
            for source in list {
                tasks.addTask {
                    do {
                        let page = try await SourceManager.search(source: source.id, query: term, page: 1)
                        return (source.id, page.items, nil)
                    } catch {
                        return (source.id, nil, error.localizedDescription)
                    }
                }
            }
            for await (id, items, error) in tasks {
                if Task.isCancelled {
                    continue
                }
                guard let index = groups.firstIndex(where: { $0.id == id }) else { continue }
                groups[index].items = items ?? []
                groups[index].error = error
                groups[index].done = true
            }
        }
        if !Task.isCancelled {
            searchedKey = key
        }
    }
}

struct GenreTile: View {
    let genre: Genre
    let hue: Double

    var body: some View {
        let secondHue = hue + 0.06 > 1 ? hue + 0.06 - 1 : hue + 0.06
        ZStack(alignment: .bottomLeading) {
            LinearGradient(
                colors: [
                    Color(hue: hue, saturation: 0.62, brightness: 0.78),
                    Color(hue: secondHue, saturation: 0.72, brightness: 0.52),
                ],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )

            Image(systemName: genre.icon)
                .font(.system(size: 46, weight: .semibold))
                .foregroundStyle(.white.opacity(0.28))
                .rotationEffect(.degrees(-12))
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                .offset(x: 6, y: -4)

            HStack(spacing: 6) {
                Image(systemName: genre.icon)
                    .font(.subheadline.weight(.semibold))
                Text(tr(genre.name))
                    .font(.headline)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }
            .foregroundStyle(.white)
            .padding(12)
        }
        .frame(height: 84)
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
    }
}
