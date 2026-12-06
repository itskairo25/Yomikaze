import SwiftUI
import UIKit

// sources from source lists: managing them in settings, and a source's own page in browse

struct SourceRoute: Hashable, Identifiable {
    var sourceID: String
    // opens the source already searching for this
    var query: String? = nil
    // one row or genre from search, shown on its own
    var pick: SourcePick? = nil
    var title: String? = nil

    var id: String { sourceID + "|" + (query ?? "") + "|" + (title ?? "") }
}

// shown in browse and search while no source is installed
struct NoSourcesView: View {
    @State private var managing = false
    @State private var installing = false
    @State private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 0)
            empty
                .fixedSize(horizontal: false, vertical: true)
            recommendedCard
                .padding(.horizontal, 20)
                .padding(.top, 8)
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .sheet(isPresented: $managing) {
            NavigationStack {
                SourceListsView()
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(tr("Done")) {
                                managing = false
                            }
                        }
                    }
            }
        }
    }

    // one good source to start with
    private var recommendedCard: some View {
        VStack(spacing: 8) {
            Text(tr("RECOMMENDED"))
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            HStack(spacing: 12) {
                SourceIcon(remote: SourceManager.recommendedIcon, size: 44)
                VStack(alignment: .leading, spacing: 2) {
                    Text(SourceManager.recommendedName)
                        .font(.headline)
                    Text(tr("A big English manga library"))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                if installing {
                    ProgressView()
                } else {
                    Button {
                        Task { await installRecommended() }
                    } label: {
                        Label(tr("Install"), systemImage: "arrow.down.circle")
                    }
                    .buttonStyle(.glass)
                }
            }
            .padding(14)
            .frame(maxWidth: 440)
            .glassEffect(.regular, in: .rect(cornerRadius: 20))
            if let failure {
                Text(failure)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
        }
    }

    private func installRecommended() async {
        installing = true
        failure = nil
        do {
            try await SourceManager.installRecommended()
        } catch {
            failure = error.localizedDescription
        }
        installing = false
    }

    private var empty: some View {
        ContentUnavailableView {
            Label(tr("No sources installed"), systemImage: "puzzlepiece.extension")
        } description: {
            Text(tr("Yomikaze doesn't come with sources. Add Yomikaze's source list and install the sources you want to read from."))
        } actions: {
            Button {
                managing = true
            } label: {
                Label(tr("Add sources"), systemImage: "plus")
            }
            .buttonStyle(.glassProminent)
            .tourAnchor("sources-button")
        }
    }
}

// installed source icons, read from disk once instead of on every redraw
@MainActor
enum SourceIconCache {
    private static var images: [String: UIImage?] = [:]

    static func image(_ id: String) -> UIImage? {
        let key = "\(id)#\(SourceManager.installedSource(id)?.version ?? 0)"
        if let known = images[key] {
            return known
        }
        let loaded = UIImage(contentsOfFile: SourceManager.iconURL(id).path)?.preparingForDisplay()
        images[key] = .some(loaded)
        return loaded
    }
}

struct SourceIcon: View {
    var installedID: String? = nil
    var remote: URL? = nil
    var size: CGFloat = 36

    var body: some View {
        Group {
            if let installedID, let image = SourceIconCache.image(installedID) {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
            } else if let remote {
                RemoteImage(url: remote, maxWidth: 120)
            } else {
                Image(systemName: "puzzlepiece.extension.fill")
                    .foregroundStyle(.tint)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(.quaternary)
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size * 0.24, style: .continuous))
    }
}

private func languagesText(_ languages: [String]) -> String {
    let shown = languages.prefix(4).map { $0.uppercased() }.joined(separator: " ")
    return languages.count > 4 ? "\(shown) +\(languages.count - 4)" : shown
}

// settings

struct SourceListsView: View {
    private struct Message: Equatable {
        var ok: Bool
        var text: String
    }

    @AppStorage(SettingsKey.showAdult) private var showAdult = false
    @State private var repos = SourceManager.repos
    @State private var installed = SourceManager.installed
    @State private var available: [AvailableSource] = []
    @State private var errors: [String] = []
    @State private var loading = false
    @State private var address = ""
    @State private var adding = false
    @State private var message: Message?
    @State private var working: Set<String> = []
    @State private var filter = ""
    @State private var language: String?
    @State private var removing: InstalledSource?

    private var newest: [String: AvailableSource] {
        Dictionary(available.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    private var languages: [String] {
        Array(Set(available.flatMap(\.languages))).sorted()
    }

    private var shown: [AvailableSource] {
        let term = filter.trimmingCharacters(in: .whitespaces)
        let matching = available.filter { source in
            (showAdult || source.contentRating < 2)
                && (language == nil || source.languages.contains(language!) || source.languages.contains("multi"))
                && (term.isEmpty || source.name.localizedCaseInsensitiveContains(term))
        }
        // the recommended source goes first
        return matching.filter { $0.id == SourceManager.recommended } + matching.filter { $0.id != SourceManager.recommended }
    }

    var body: some View {
        Form {
            listsSection

            if !installed.isEmpty {
                Section(tr("Installed sources")) {
                    ForEach(installed) { source in
                        installedRow(source)
                    }
                    .onDelete { offsets in
                        if let first = offsets.first {
                            removing = installed[first]
                        }
                    }
                }
            }

            if !repos.isEmpty {
                availableSection
            }

            Section {
                ZoomLink {
                    OPDSSourcesView()
                } label: {
                    HStack {
                        Label(tr("Your own servers"), systemImage: "server.rack")
                        Spacer()
                        Text(OPDS.servers.isEmpty ? tr("None") : "\(OPDS.servers.count)")
                            .foregroundStyle(.secondary)
                    }
                }
            } footer: {
                Text(tr("Read from your own server over OPDS: Komga, Kavita, Calibre-Web, Suwayomi and others. Its catalog shows up in Browse."))
            }
        }
        .scrollContentBackground(.hidden)
        .background {
            AmbientBackground()
        }
        .navigationTitle(tr("Sources"))
        .task {
            if available.isEmpty && !repos.isEmpty {
                await loadAvailable()
            }
        }
        .refreshable {
            await loadAvailable()
        }
        .confirmationDialog(tr("Remove this source?"), isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible) {
            Button(tr("Remove"), role: .destructive) {
                if let removing {
                    SourceManager.uninstall(removing.id)
                }
                removing = nil
                installed = SourceManager.installed
            }
        } message: {
            Text(tr("Series from it stay in your library, but can't be opened until the source is installed again."))
        }
    }

    private var listsSection: some View {
        Section {
            ForEach(repos) { repo in
                HStack(spacing: 12) {
                    Image(systemName: "list.bullet.rectangle.fill")
                        .foregroundStyle(.tint)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(repo.name)
                        Text(repo.url)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
            }
            .onDelete { offsets in
                for index in offsets {
                    SourceManager.removeRepo(repos[index].url)
                }
                repos = SourceManager.repos
                Task { await loadAvailable() }
            }

            if !repos.contains(where: { $0.url == SourceManager.yomikazeList }) {
                Button {
                    Task { await add(SourceManager.yomikazeList) }
                } label: {
                    Label(tr("Add Yomikaze's source list"), systemImage: "plus.circle.fill")
                        .font(.body.weight(.semibold))
                }
                .disabled(adding)
            }

            HStack {
                TextField(tr("Address of a source list"), text: $address)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .onSubmit {
                        Task { await add(address) }
                    }
                if adding {
                    ProgressView()
                } else {
                    Button(tr("Add")) {
                        Task { await add(address) }
                    }
                    .disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }

            if let message {
                Label(message.text, systemImage: message.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(message.ok ? .green : .red)
            }
        } header: {
            Text(tr("Source lists"))
        } footer: {
            Text(tr("A source list is a web address with sources to pick from. Add Yomikaze's own list with one tap, or paste the address of another list, like a raw GitHub link to its index.json."))
        }
    }

    private func installedRow(_ source: InstalledSource) -> some View {
        HStack(spacing: 12) {
            SourceIcon(installedID: source.id)
            VStack(alignment: .leading, spacing: 2) {
                Text(source.name)
                Text("v\(source.version) · \(languagesText(source.languages))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .alignmentGuide(.listRowSeparatorLeading) { d in d[.leading] }
            Spacer(minLength: 8)
            if let update = newest[source.id], update.version > source.version, !update.legacy {
                if working.contains(source.id) {
                    ProgressView()
                } else {
                    Button(tr("Update")) {
                        Task { await install(update) }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
            }
        }
    }

    private var availableSection: some View {
        Section {
            HStack {
                Image(systemName: "magnifyingglass")
                    .foregroundStyle(.secondary)
                    .frame(width: 36)
                TextField(tr("Filter sources"), text: $filter)
                    .autocorrectionDisabled()
                    .alignmentGuide(.listRowSeparatorLeading) { d in d[.leading] }
                Menu {
                    Picker(tr("Language"), selection: $language) {
                        Text(tr("All languages")).tag(String?.none)
                        ForEach(languages, id: \.self) { code in
                            Text(code.uppercased()).tag(String?.some(code))
                        }
                    }
                } label: {
                    Text(language?.uppercased() ?? tr("All"))
                        .font(.footnote.weight(.semibold))
                }
            }
            if loading && available.isEmpty {
                HStack {
                    Spacer()
                    ProgressView()
                    Spacer()
                }
            }
            ForEach(shown) { source in
                availableRow(source)
            }
        } header: {
            Text(tr("Available sources"))
        } footer: {
            if !errors.isEmpty {
                Text(errors.joined(separator: "\n"))
            } else if !loading && shown.isEmpty {
                Text(tr("Nothing here."))
            }
        }
    }

    private func availableRow(_ source: AvailableSource) -> some View {
        let installedVersion = installed.first { $0.id == source.id }?.version
        return HStack(spacing: 12) {
            SourceIcon(installedID: installedVersion != nil ? source.id : nil, remote: source.icon)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(source.name)
                        .lineLimit(1)
                    if source.contentRating >= 2 {
                        Text("18+")
                            .font(.caption2.weight(.bold))
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(.red.opacity(0.18), in: Capsule())
                            .foregroundStyle(.red)
                            .fixedSize()
                    }
                }
                HStack(spacing: 6) {
                    Text("v\(source.version) · \(languagesText(source.languages))")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                    // the badge sits on the second line so long names don't push it around
                    if source.id == SourceManager.recommended {
                        HStack(spacing: 3) {
                            Image(systemName: "star.fill")
                            Text(tr("Recommended"))
                        }
                        .font(.caption2.weight(.bold))
                        .lineLimit(1)
                        .fixedSize()
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(Color.accentColor.opacity(0.18), in: Capsule())
                        .foregroundStyle(.tint)
                    }
                }
            }
            .alignmentGuide(.listRowSeparatorLeading) { d in d[.leading] }
            Spacer(minLength: 8)
            if working.contains(source.id) {
                ProgressView()
            } else if source.legacy {
                Text(tr("Not supported"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else if let installedVersion {
                if source.version > installedVersion {
                    Button(tr("Update")) {
                        Task { await install(source) }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                } else {
                    Image(systemName: "checkmark.circle.fill")
                        .foregroundStyle(.green)
                }
            } else {
                Button(tr("Install")) {
                    Task { await install(source) }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
        }
    }

    private func add(_ typed: String) async {
        let trimmed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !adding else { return }
        adding = true
        message = nil
        defer { adding = false }
        do {
            let repo = try await SourceManager.addRepo(trimmed)
            if trimmed == address.trimmingCharacters(in: .whitespacesAndNewlines) {
                address = ""
            }
            repos = SourceManager.repos
            message = Message(ok: true, text: tr("Added {name}.", ["name": repo.name]))
            await loadAvailable()
        } catch {
            message = Message(ok: false, text: error.localizedDescription)
        }
    }

    private func loadAvailable() async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        let result = await SourceManager.available()
        available = result.sources
        errors = result.errors
        installed = SourceManager.installed
    }

    private func install(_ source: AvailableSource) async {
        guard !working.contains(source.id) else { return }
        working.insert(source.id)
        defer { working.remove(source.id) }
        do {
            let done = try await SourceManager.install(source)
            message = Message(ok: true, text: tr("{name} is ready, find it in Browse.", ["name": done.name]))
        } catch {
            message = Message(ok: false, text: error.localizedDescription)
        }
        installed = SourceManager.installed
    }
}

// a source's own page

struct SourceCatalogView: View {
    let route: SourceRoute

    @State private var shelves: [SourceShelf] = []
    @State private var genres: [SourceGenre] = []
    @State private var shelf = 0
    @State private var items: [MangaSummary] = []
    @State private var page = 1
    @State private var hasMore = true
    @State private var loading = false
    @State private var errorMessage: String?
    @State private var query = ""
    @State private var searched: String?
    @State private var generation = 0
    @State private var openGenre: SourceRoute?

    private let columns = [GridItem(.adaptive(minimum: 104, maximum: 170), spacing: 16, alignment: .top)]

    private var source: InstalledSource? {
        SourceManager.installedSource(route.sourceID)
    }

    private var title: String {
        route.title ?? source?.name ?? tr("Sources")
    }

    // the first page of a row gets the big layout, a search or a single row stays a plain grid
    private var featured: Bool {
        searched == nil && route.pick == nil && items.count >= 8
    }

    private var currentShelf: SourceShelf? {
        shelves.indices.contains(shelf) ? shelves[shelf] : nil
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 22) {
                if route.pick == nil, searched == nil, shelves.count > 1 || !genres.isEmpty {
                    pills
                }

                if let errorMessage, items.isEmpty {
                    ErrorStateView(message: errorMessage) {
                        Task { await load(reset: true) }
                    }
                    .padding(.top, 40)
                } else if source == nil {
                    ContentUnavailableView(tr("This source was removed."), systemImage: "puzzlepiece.extension")
                        .padding(.top, 40)
                } else {
                    if featured {
                        featuredTop
                    }
                    let rest = featured ? Array(items.dropFirst(7)) : items
                    if featured && !rest.isEmpty {
                        Text(tr("More to read"))
                            .font(.title3.weight(.bold))
                    }
                    LazyVGrid(columns: columns, spacing: 20) {
                        ForEach(rest) { manga in
                            NavigationLink(value: manga) {
                                BrowseCard(manga: manga)
                            }
                            .buttonStyle(.plain)
                            .onAppear {
                                if manga.id == items.last?.id {
                                    Task { await load(reset: false) }
                                }
                            }
                        }
                    }
                    if loading {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, items.isEmpty ? 60 : 12)
                    } else if items.isEmpty {
                        Text(tr("Nothing here."))
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity)
                            .padding(.top, 40)
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 24)
        }
        .background {
            AmbientBackground()
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            // the source's picture next to its name
            ToolbarItem(placement: .principal) {
                HStack(spacing: 8) {
                    SourceIcon(installedID: route.sourceID, size: 26)
                    Text(title)
                        .font(.headline)
                        .lineLimit(1)
                }
            }
        }
        .searchable(text: $query, prompt: tr("Search {name}", ["name": source?.name ?? ""]))
        .onSubmit(of: .search) {
            let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
            searched = term.isEmpty ? nil : term
            Task { await load(reset: true) }
        }
        .onChange(of: query) { _, new in
            if new.isEmpty && searched != nil {
                searched = nil
                Task { await load(reset: true) }
            }
        }
        .navigationDestination(item: $openGenre) { route in
            SourceCatalogView(route: route)
        }
        .refreshable {
            await load(reset: true)
        }
        .task {
            if shelves.isEmpty, let source {
                shelves = SourceDiscover.shelves(source)
                genres = SourceDiscover.genres(source)
            }
            if items.isEmpty && !loading {
                if let wanted = route.query, !wanted.isEmpty, searched == nil {
                    query = wanted
                    searched = wanted
                }
                await load(reset: true)
            }
        }
    }

    // the first one big, the next six as a ranked strip
    @ViewBuilder
    private var featuredTop: some View {
        if let first = items.first {
            NavigationLink(value: first) {
                HeroCard(manga: first, caption: (currentShelf?.shownTitle ?? tr("Popular")).uppercased())
            }
            .buttonStyle(.plain)
        }
        let ranked = Array(items.dropFirst().prefix(6))
        if !ranked.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                Text(tr("Top picks"))
                    .font(.title3.weight(.bold))
                ScrollView(.horizontal) {
                    HStack(alignment: .top, spacing: 16) {
                        ForEach(Array(ranked.enumerated()), id: \.element.id) { index, manga in
                            NavigationLink(value: manga) {
                                RankedCard(manga: manga, rank: index + 2)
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

    private var pills: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(Array(shelves.enumerated()), id: \.offset) { index, item in
                    pill(item.shownTitle, icon: item.icon, selected: shelf == index) {
                        guard shelf != index else { return }
                        shelf = index
                        Task { await load(reset: true) }
                    }
                }
                if !genres.isEmpty {
                    Menu {
                        ForEach(genres) { genre in
                            Button(tr(genre.name)) {
                                openGenre = SourceRoute(sourceID: route.sourceID, pick: genre.pick, title: tr(genre.name))
                            }
                        }
                    } label: {
                        pillLabel(tr("Genres"), icon: "square.grid.2x2.fill", selected: false, trailing: "chevron.down")
                    }
                }
            }
            .padding(.vertical, 2)
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
    }

    private func pill(_ text: String, icon: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            pillLabel(text, icon: icon, selected: selected)
        }
        .buttonStyle(.plain)
    }

    private func pillLabel(_ text: String, icon: String, selected: Bool, trailing: String? = nil) -> some View {
        HStack(spacing: 6) {
            Image(systemName: icon)
                .font(.caption.weight(.semibold))
            Text(text)
                .font(.subheadline.weight(.semibold))
                .lineLimit(1)
            if let trailing {
                Image(systemName: trailing)
                    .font(.caption2.weight(.bold))
            }
        }
        .foregroundStyle(selected ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .padding(.horizontal, 14)
        .frame(height: 36)
        .background {
            if selected {
                Capsule()
                    .fill(Color.accentColor)
            } else {
                Capsule()
                    .fill(.thinMaterial)
            }
        }
        .contentShape(Capsule())
    }

    private func load(reset: Bool) async {
        if reset {
            generation += 1
            items = []
            page = 1
            hasMore = true
            errorMessage = nil
            loading = false
        }
        guard !loading, hasMore, let source else { return }
        let mine = generation
        loading = true
        defer {
            if mine == generation {
                loading = false
            }
        }
        do {
            let result: ResultPage
            if let searched {
                result = try await SourceManager.search(source: source.id, query: searched, page: page)
            } else if let pick = route.pick ?? currentShelf?.pick {
                result = try await SourceManager.browse(source: source.id, pick: pick, page: page)
            } else {
                result = try await SourceManager.search(source: source.id, query: nil, page: page)
            }
            guard mine == generation else { return }
            let known = Set(items.map(\.id))
            let fresh = result.items.filter { !known.contains($0.id) }
            items += fresh
            hasMore = result.hasMore && !fresh.isEmpty
            page += 1
        } catch {
            guard mine == generation else { return }
            errorMessage = error.localizedDescription
            hasMore = false
        }
    }
}
