import SwiftData
import SwiftUI
import UniformTypeIdentifiers

enum LibrarySort: String, CaseIterable, Identifiable {
    case recentlyAdded
    case lastRead
    case title

    var id: String { rawValue }

    var name: String {
        switch self {
        case .recentlyAdded: return tr("Recently added")
        case .lastRead: return tr("Last read")
        case .title: return tr("Title")
        }
    }
}

enum LibrarySection: String, CaseIterable, Identifiable {
    case saved
    case downloads

    var id: String { rawValue }

    var title: String {
        switch self {
        case .saved: return tr("Saved")
        case .downloads: return tr("Downloads")
        }
    }
}

enum LibraryFilter: String, CaseIterable, Identifiable, Codable {
    case unread
    case started
    case notStarted
    case completed
    case downloaded

    var id: String { rawValue }

    var title: String {
        switch self {
        case .unread: return tr("Unread chapters")
        case .started: return tr("Started")
        case .notStarted: return tr("Not started")
        case .completed: return tr("Completed series")
        case .downloaded: return tr("Downloaded")
        }
    }

    var icon: String {
        switch self {
        case .unread: return "circle.badge"
        case .started: return "book"
        case .notStarted: return "book.closed"
        case .completed: return "flag.checkered"
        case .downloaded: return "arrow.down.circle"
        }
    }
}

// a saved set of filters with a name, picked with one tap
struct FilterGroup: Codable, Hashable, Identifiable {
    var name: String
    var filters: [LibraryFilter]
    // empty means every category
    var category: String = ""

    var id: String { name }
}

struct DownloadGroup: Identifiable {
    let id: String
    let title: String
    let chapterCount: Int
}

struct LibraryView: View {
    @Environment(AppRouter.self) private var router
    @Environment(\.modelContext) private var context

    @Query(filter: #Predicate<SavedManga> { $0.inLibrary }, sort: \SavedManga.dateAdded, order: .reverse)
    private var library: [SavedManga]
    @Query(sort: \DownloadedChapter.downloadedAt, order: .reverse)
    private var downloads: [DownloadedChapter]
    @Query(filter: #Predicate<ChapterProgress> { $0.completed })
    private var finished: [ChapterProgress]

    @AppStorage(SettingsKey.librarySort) private var sortRaw = LibrarySort.recentlyAdded.rawValue
    @AppStorage(SettingsKey.libraryCategories) private var categoriesRaw = ""
    @AppStorage(SettingsKey.libraryView) private var viewRaw = "grid"
    @AppStorage(SettingsKey.libraryColumns) private var columnCount = 0
    @AppStorage(SettingsKey.libraryFilters) private var filtersRaw = ""
    @AppStorage(SettingsKey.libraryFilterGroups) private var groupsRaw = ""
    // empty means all
    @State private var selectedCategory = ""
    @AppStorage(SettingsKey.libraryCategoryIcons) private var categoryIconsRaw = ""
    @State private var categoryEditor: CategoryEditTarget?
    @State private var searchText = ""
    // unread chapters of each series, from the saved chapter lists
    @State private var unread: [String: Int] = [:]
    @State private var unreadFor: UnreadKey?
    @State private var showNewGroup = false
    @State private var newGroupName = ""
    @State private var showImporter = false
    @State private var pendingFiles: [URL] = []
    @State private var showImportName = false
    @State private var importTitle = ""
    @State private var isImporting = false
    @State private var importMessage: String?
    @State private var deleteLocal: SavedManga?
    @Namespace private var zoomNamespace

    private let network = NetworkMonitor.shared
    private let downloader = DownloadManager.shared
    private let feed = FeedStore.shared

    private static let archiveTypes: [UTType] = {
        var types: [UTType] = [.zip]
        if let comic = UTType(filenameExtension: "cbz") {
            types.append(comic)
        }
        return types
    }()

    private var columns: [GridItem] {
        if columnCount > 0 {
            return Array(repeating: GridItem(.flexible(), spacing: 14, alignment: .top), count: columnCount)
        }
        return [GridItem(.adaptive(minimum: 100, maximum: 170), spacing: 14, alignment: .top)]
    }

    private var columnChoices: [Int] {
        UIDevice.current.userInterfaceIdiom == .pad ? [0, 3, 4, 5, 6, 7, 8, 9, 10] : [0, 2, 3, 4, 5]
    }

    private var isList: Bool {
        viewRaw == "list"
    }

    private var sorted: [SavedManga] {
        switch LibrarySort(rawValue: sortRaw) ?? .recentlyAdded {
        case .recentlyAdded:
            return library
        case .lastRead:
            return library.sorted { $0.lastReadAt > $1.lastReadAt }
        case .title:
            return library.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        }
    }

    private var categoryStyles: [String: CategoryStyle] {
        CategoryStyle.load(categoryIconsRaw)
    }

    private var categories: [String] {
        categoriesRaw.split(separator: "\n").map(String.init)
    }

    private var filters: Set<LibraryFilter> {
        Set(filtersRaw.split(separator: "\n").compactMap { LibraryFilter(rawValue: String($0)) })
    }

    private func setFilters(_ value: Set<LibraryFilter>) {
        filtersRaw = LibraryFilter.allCases.filter { value.contains($0) }.map(\.rawValue).joined(separator: "\n")
    }

    private var groups: [FilterGroup] {
        guard let data = groupsRaw.data(using: .utf8),
              let decoded = try? JSONDecoder().decode([FilterGroup].self, from: data)
        else { return [] }
        return decoded
    }

    private func setGroups(_ value: [FilterGroup]) {
        guard let data = try? JSONEncoder().encode(value) else { return }
        groupsRaw = String(decoding: data, as: UTF8.self)
    }

    private var needle: String {
        searchText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var filtered: [SavedManga] {
        let active = filters
        let downloadedIDs = Set(downloads.map(\.mangaID))
        return sorted.filter { item in
            if !selectedCategory.isEmpty && item.category != selectedCategory {
                return false
            }
            if !needle.isEmpty && !item.title.localizedCaseInsensitiveContains(needle) {
                return false
            }
            return active.allSatisfy { matches(item, $0, downloadedIDs: downloadedIDs) }
        }
    }

    private func matches(_ manga: SavedManga, _ filter: LibraryFilter, downloadedIDs: Set<String>) -> Bool {
        switch filter {
        case .unread:
            return (unread[manga.mangaID] ?? 0) > 0
        case .started:
            return manga.hasHistory
        case .notStarted:
            return !manga.hasHistory
        case .completed:
            let status = manga.status.lowercased()
            return status.contains("complete") || status.contains("finished") || status.contains("ended")
        case .downloaded:
            return LocalLibrary.isLocal(manga.mangaID) || downloadedIDs.contains(manga.mangaID)
        }
    }

    private var downloadGroups: [DownloadGroup] {
        var order: [String] = []
        var titles: [String: String] = [:]
        var counts: [String: Int] = [:]
        for item in downloads {
            if counts[item.mangaID] == nil {
                order.append(item.mangaID)
                titles[item.mangaID] = item.mangaTitle
            }
            counts[item.mangaID, default: 0] += 1
        }
        return order
            .map { DownloadGroup(id: $0, title: titles[$0] ?? "", chapterCount: counts[$0] ?? 0) }
            .filter { needle.isEmpty || $0.title.localizedCaseInsensitiveContains(needle) }
    }

    // what an update check looks at
    private var feedSeries: [(id: String, title: String)] {
        library.map { (id: $0.mangaID, title: $0.title) }
    }

    // kept in the router so the app can jump to downloads when offline
    private var section: LibrarySection {
        router.librarySection
    }

    private struct UnreadKey: Hashable {
        let series: [String]
        let finished: Int
    }

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 18) {
                Picker(tr("Section"), selection: Binding(get: { router.librarySection }, set: { router.librarySection = $0 })) {
                    ForEach(LibrarySection.allCases) { option in
                        Text(option.title).tag(option)
                    }
                }
                .pickerStyle(.segmented)

                if !network.isOnline {
                    OfflineBanner()
                }

                if isImporting {
                    Label(tr("Importing…"), systemImage: "tray.and.arrow.down")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }

                switch section {
                case .saved:
                    savedContent
                case .downloads:
                    downloadsContent
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 24)
        }
        .background {
            AmbientBackground()
        }
        .navigationTitle(tr("Library"))
        // always shown, so it doesn't slide in when the tab opens
        .searchable(text: $searchText, placement: .navigationBarDrawer(displayMode: .always), prompt: tr("Find in library"))
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                ZoomLink {
                    UpdatesView(series: feedSeries)
                } label: {
                    UpdatesBellLabel(count: feed.unseen)
                }
                .tourAnchor("updates-button")
            }
            if section == .saved {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        showImporter = true
                    } label: {
                        Image(systemName: "square.and.arrow.down")
                    }
                    .accessibilityLabel(tr("Import CBZ or ZIP files"))
                    .disabled(isImporting)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    optionsMenu
                }
            }
            ProfileToolbarItem()
        }
        .navigationDestination(for: MangaSummary.self) { manga in
            MangaDetailView(manga: manga)
                .navigationTransition(.zoom(sourceID: manga.id, in: zoomNamespace))
        }
        .environment(\.zoomNamespace, zoomNamespace)
        .task(id: UnreadKey(series: library.map(\.mangaID), finished: finished.count)) {
            let key = UnreadKey(series: library.map(\.mangaID), finished: finished.count)
            guard key != unreadFor else { return }
            await refreshUnread()
            if !Task.isCancelled {
                unreadFor = key
            }
        }
        .fileImporter(isPresented: $showImporter, allowedContentTypes: Self.archiveTypes, allowsMultipleSelection: true) { result in
            switch result {
            case .success(let urls):
                guard !urls.isEmpty else { return }
                pendingFiles = urls
                importTitle = ""
                showImportName = true
            case .failure(let error):
                importMessage = error.localizedDescription
            }
        }
        .alert(tr("Import files"), isPresented: $showImportName) {
            TextField(tr("Series name"), text: $importTitle)
            Button(tr("Import")) {
                runImport()
            }
            Button(tr("Cancel"), role: .cancel) {
                pendingFiles = []
            }
        } message: {
            Text(tr("{n} files. Each file becomes a chapter.", ["n": pendingFiles.count]) + " " + tr("Leave it empty to take the name from each file."))
        }
        .alert(tr("New filter group"), isPresented: $showNewGroup) {
            TextField(tr("Name"), text: $newGroupName)
            Button(tr("Save")) {
                saveGroup(newGroupName)
            }
            Button(tr("Cancel"), role: .cancel) {}
        } message: {
            Text(tr("Saves the filters and the category that are on now."))
        }
        .alert(
            tr("Import"),
            isPresented: Binding(get: { importMessage != nil }, set: { if !$0 { importMessage = nil } })
        ) {
            Button(tr("OK")) {
                importMessage = nil
            }
        } message: {
            Text(importMessage ?? "")
        }
        .confirmationDialog(
            tr("Delete imported files"),
            isPresented: Binding(get: { deleteLocal != nil }, set: { if !$0 { deleteLocal = nil } }),
            titleVisibility: .visible,
            presenting: deleteLocal
        ) { item in
            Button(tr("Delete for good"), role: .destructive) {
                deleteImported(item)
            }
        } message: { _ in
            Text(tr("The pictures of this series are removed from this iPhone."))
        }
    }

    private var optionsMenu: some View {
        Menu {
            Picker(tr("Sort by"), selection: $sortRaw) {
                ForEach(LibrarySort.allCases) { sort in
                    Text(sort.name).tag(sort.rawValue)
                }
            }
            .pickerStyle(.menu)

            Section(tr("View")) {
                Picker(tr("View"), selection: $viewRaw) {
                    Label(tr("Grid"), systemImage: "square.grid.2x2").tag("grid")
                    Label(tr("List"), systemImage: "list.bullet").tag("list")
                }
                if !isList {
                    Picker(tr("Columns"), selection: $columnCount) {
                        ForEach(columnChoices, id: \.self) { count in
                            Text(count == 0 ? tr("Auto") : "\(count)").tag(count)
                        }
                    }
                    .pickerStyle(.menu)
                }
            }

            Section(tr("Filter")) {
                ForEach(LibraryFilter.allCases) { filter in
                    Toggle(isOn: Binding(
                        get: { filters.contains(filter) },
                        set: { on in toggleFilter(filter, on: on) }
                    )) {
                        Label(filter.title, systemImage: filter.icon)
                    }
                }
                if !filters.isEmpty || !selectedCategory.isEmpty {
                    Button {
                        newGroupName = ""
                        showNewGroup = true
                    } label: {
                        Label(tr("Save as filter group…"), systemImage: "line.3.horizontal.decrease.circle")
                    }
                }
                if !filters.isEmpty {
                    Button {
                        setFilters([])
                    } label: {
                        Label(tr("Clear filters"), systemImage: "xmark.circle")
                    }
                }
            }
        } label: {
            Image(systemName: filters.isEmpty ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill")
        }
    }

    // started and not started can't both be on
    private func toggleFilter(_ filter: LibraryFilter, on: Bool) {
        var value = filters
        if on {
            value.insert(filter)
            if filter == .started {
                value.remove(.notStarted)
            } else if filter == .notStarted {
                value.remove(.started)
            }
        } else {
            value.remove(filter)
        }
        setFilters(value)
    }

    @ViewBuilder
    private var savedContent: some View {
        if library.isEmpty {
            ContentUnavailableView {
                Label(tr("Your library is empty"), systemImage: "books.vertical")
            } description: {
                Text(tr("Tap the bookmark on any series to keep it here. Everything is stored on this iPhone."))
            } actions: {
                Button(tr("Browse manga")) {
                    router.selectedTab = .browse
                }
                .buttonStyle(.glassProminent)
                Button(tr("Import CBZ or ZIP files")) {
                    showImporter = true
                }
                .buttonStyle(.glass)
            }
            .padding(.top, 40)
        } else {
            categoryBar

            let items = filtered
            if items.isEmpty {
                if !needle.isEmpty || !filters.isEmpty {
                    ContentUnavailableView {
                        Label(tr("Nothing matches"), systemImage: "line.3.horizontal.decrease")
                    } description: {
                        Text(tr("Try another name or turn some filters off."))
                    } actions: {
                        Button(tr("Clear search and filters")) {
                            searchText = ""
                            setFilters([])
                        }
                        .buttonStyle(.glass)
                    }
                    .padding(.top, 30)
                } else {
                    ContentUnavailableView {
                        Label(tr("Nothing in {category}", ["category": selectedCategory]), systemImage: "folder")
                    } description: {
                        Text(tr("Touch and hold a series, then choose Move to category."))
                    }
                    .padding(.top, 30)
                }
            }

            if isList {
                LazyVStack(spacing: 10) {
                    ForEach(items) { item in
                        NavigationLink(value: item.summary) {
                            MangaRow(manga: item.summary, detail: listLine(item))
                        }
                        .buttonStyle(.plain)
                        .contextMenu {
                            itemMenu(item)
                        }
                    }
                }
            } else {
                LazyVGrid(columns: columns, spacing: 18) {
                    ForEach(items) { item in
                        NavigationLink(value: item.summary) {
                            MangaCard(
                                manga: item.summary,
                                subtitle: item.hasHistory ? item.lastChapterName : tr("Not started")
                            )
                        }
                        .buttonStyle(.plain)
                        .contextMenu {
                            itemMenu(item)
                        }
                    }
                }
            }
        }
    }

    // progress and unread chapters under the title in list view
    private func listLine(_ item: SavedManga) -> String {
        var parts: [String] = []
        if item.hasHistory {
            parts.append(item.lastChapterName)
        } else {
            parts.append(tr("Not started"))
        }
        if let count = unread[item.mangaID], count > 0 {
            parts.append(tr("{n} unread", ["n": count]))
        }
        let meta = item.summary.metaLine
        if !meta.isEmpty {
            parts.append(meta == "Local" ? tr("Imported") : meta)
        }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder
    private func itemMenu(_ item: SavedManga) -> some View {
        if item.hasHistory {
            Button {
                router.resume(item)
            } label: {
                Label(tr("Continue reading"), systemImage: "play.fill")
            }
        }
        Menu {
            Button {
                item.category = ""
            } label: {
                Label(tr("None"), systemImage: item.category.isEmpty ? "checkmark" : "minus")
            }
            ForEach(categories, id: \.self) { name in
                Button {
                    item.category = name
                } label: {
                    Label(name, systemImage: item.category == name ? "checkmark" : (categoryStyles[name] ?? CategoryStyle()).symbol)
                }
            }
        } label: {
            Label(tr("Move to category"), systemImage: "folder")
        }
        Button(role: .destructive) {
            item.inLibrary = false
            if !item.hasHistory {
                context.delete(item)
            }
        } label: {
            Label(tr("Remove from library"), systemImage: "bookmark.slash")
        }
        if LocalLibrary.isLocal(item.mangaID) {
            Button(role: .destructive) {
                deleteLocal = item
            } label: {
                Label(tr("Delete imported files"), systemImage: "trash")
            }
        }
    }

    private var categoryBar: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                categoryChip(title: tr("All"), systemImage: "square.grid.2x2.fill", name: "")

                let styles = categoryStyles
                ForEach(categories, id: \.self) { name in
                    let style = styles[name] ?? CategoryStyle()
                    categoryChip(title: name, systemImage: style.symbol, name: name, tint: style.tint)
                        .contextMenu {
                            Button {
                                categoryEditor = CategoryEditTarget(name: name, style: style)
                            } label: {
                                Label(tr("Change icon"), systemImage: "paintpalette")
                            }
                            Button(role: .destructive) {
                                deleteCategory(name)
                            } label: {
                                Label(tr("Delete category"), systemImage: "trash")
                            }
                        }
                }

                Button {
                    categoryEditor = CategoryEditTarget(name: nil, style: CategoryStyle())
                } label: {
                    Image(systemName: "plus")
                        .font(.subheadline.weight(.semibold))
                        .frame(width: 36, height: 36)
                        .background(.quaternary, in: Circle())
                }
                .buttonStyle(.plain)

                ForEach(groups) { group in
                    groupChip(group)
                }
            }
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
        .sheet(item: $categoryEditor) { target in
            CategoryEditor(editing: target.name, start: target.style, taken: categories) { name, style in
                if target.name == nil {
                    addCategory(name)
                }
                setCategoryStyle(name, style)
            }
        }
    }

    private func categoryChip(title: String, systemImage: String, name: String, tint: Color? = nil) -> some View {
        let selected = selectedCategory == name
        let count = name.isEmpty ? library.count : library.filter { $0.category == name }.count

        return Button {
            withAnimation(.snappy(duration: 0.25)) {
                selectedCategory = name
            }
        } label: {
            chipLabel(title: title, systemImage: systemImage, count: "\(count)", selected: selected, tint: tint)
        }
        .buttonStyle(.plain)
    }

    // a saved filter group: its filters and category on, or off again
    private func groupChip(_ group: FilterGroup) -> some View {
        let selected = filters == Set(group.filters) && selectedCategory == group.category
        return Button {
            withAnimation(.snappy(duration: 0.25)) {
                if selected {
                    setFilters([])
                    selectedCategory = ""
                } else {
                    setFilters(Set(group.filters))
                    selectedCategory = categories.contains(group.category) ? group.category : ""
                }
            }
        } label: {
            chipLabel(title: group.name, systemImage: "line.3.horizontal.decrease.circle.fill", count: nil, selected: selected)
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button(role: .destructive) {
                setGroups(groups.filter { $0.name != group.name })
            } label: {
                Label(tr("Delete filter group"), systemImage: "trash")
            }
        }
    }

    private func chipLabel(title: String, systemImage: String, count: String?, selected: Bool, tint: Color? = nil) -> some View {
        HStack(spacing: 6) {
            Image(systemName: systemImage)
                .font(.caption)
                .foregroundStyle(selected || tint == nil ? AnyShapeStyle(.foreground) : AnyShapeStyle(tint!))
            Text(title)
                .font(.subheadline.weight(.semibold))
                .lineLimit(1)
            if let count {
                Text(count)
                    .font(.caption.weight(.semibold).monospacedDigit())
                    .opacity(0.7)
            }
        }
        .foregroundStyle(selected ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
        .padding(.horizontal, 14)
        .frame(height: 36)
        .background(selected ? (tint.map { AnyShapeStyle($0) } ?? AnyShapeStyle(.tint)) : AnyShapeStyle(.quaternary), in: Capsule())
        .contentShape(Capsule())
    }

    private func setCategoryStyle(_ name: String, _ style: CategoryStyle?) {
        var styles = categoryStyles
        styles[name] = style
        categoryIconsRaw = CategoryStyle.save(styles)
    }

    private func addCategory(_ raw: String) {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !categories.contains(where: { $0.caseInsensitiveCompare(name) == .orderedSame }) else { return }
        categoriesRaw = (categories + [name]).joined(separator: "\n")
        selectedCategory = name
    }

    // series in the category stay in the library without one
    private func deleteCategory(_ name: String) {
        for item in library where item.category == name {
            item.category = ""
        }
        categoriesRaw = categories.filter { $0 != name }.joined(separator: "\n")
        setCategoryStyle(name, nil)
        if selectedCategory == name {
            selectedCategory = ""
        }
    }

    private func saveGroup(_ raw: String) {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        let group = FilterGroup(
            name: name,
            filters: LibraryFilter.allCases.filter { filters.contains($0) },
            category: selectedCategory
        )
        // the same name is replaced
        setGroups(groups.filter { $0.name.caseInsensitiveCompare(name) != .orderedSame } + [group])
    }

    // counted off the main thread, the chapter lists are read from disk
    private func refreshUnread() async {
        let ids = library.map(\.mangaID)
        let done = Set(finished.map(\.chapterID))
        let counts = await Task.detached(priority: .utility) { () -> [String: Int] in
            var result: [String: Int] = [:]
            for id in ids {
                let chapters = DiskCache.load([Chapter].self, name: DiskCache.chaptersName(id)) ?? []
                result[id] = chapters.filter { !done.contains($0.id) }.count
            }
            return result
        }.value
        if !Task.isCancelled {
            unread = counts
        }
    }

    private func runImport() {
        let files = pendingFiles
        let title = importTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        pendingFiles = []
        guard !files.isEmpty else { return }
        isImporting = true
        Task {
            let result = await Task.detached(priority: .userInitiated) {
                LocalLibrary.importFiles(files, title: title.isEmpty ? nil : title)
            }.value
            isImporting = false
            var chapters = 0
            for item in result.series {
                chapters += item.chapters
                let manga = context.upsertManga(id: item.mangaID, title: item.title)
                manga.title = item.title
                manga.type = "Local"
                if !manga.inLibrary {
                    manga.inLibrary = true
                    manga.dateAdded = Date()
                }
                // the chapter list opens at once, like a series fetched before
                if let list = try? LocalLibrary.chapters(item.mangaID) {
                    DiskCache.save(list, name: DiskCache.chaptersName(item.mangaID))
                }
                if let detail = try? LocalLibrary.detail(item.mangaID) {
                    DiskCache.save(detail, name: DiskCache.detailName(item.mangaID))
                }
            }
            try? context.save()
            var lines: [String] = []
            if chapters > 0 {
                lines.append(tr("Imported {n} chapters", ["n": chapters]))
            }
            if let first = result.failed.first {
                lines.append(tr("{n} files couldn't be imported. {file}: {error}", ["n": result.failed.count, "file": first.name, "error": first.error]))
            }
            importMessage = lines.joined(separator: "\n")
            // so the new series is in sight
            if chapters > 0 {
                selectedCategory = ""
                searchText = ""
            }
        }
    }

    // the imported pictures, the series and its reading progress
    private func deleteImported(_ item: SavedManga) {
        let id = item.mangaID
        LocalLibrary.delete(id)
        try? context.delete(model: ChapterProgress.self, where: #Predicate<ChapterProgress> { $0.mangaID == id })
        context.delete(item)
        try? context.save()
        DiskCache.remove(name: DiskCache.chaptersName(id))
        DiskCache.remove(name: DiskCache.detailName(id))
        deleteLocal = nil
    }

    @ViewBuilder
    private var downloadsContent: some View {
        let groups = downloadGroups

        if downloader.activeCount > 0 {
            Label(tr("Downloading {n} chapters...", ["n": downloader.activeCount]), systemImage: "arrow.down.circle")
                .font(.footnote.weight(.medium))
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }

        if groups.isEmpty {
            ContentUnavailableView {
                Label(tr("No downloads yet"), systemImage: "arrow.down.circle")
            } description: {
                Text(tr("Download chapters from a series page to read them without a connection."))
            }
            .padding(.top, 40)
        } else {
            ForEach(groups) { group in
                HStack(spacing: 4) {
                    NavigationLink(value: MangaSummary(id: group.id, title: group.title)) {
                        MangaRow(
                            manga: MangaSummary(id: group.id, title: group.title),
                            detail: group.chapterCount == 1 ? tr("1 chapter downloaded") : tr("{n} chapters downloaded", ["n": group.chapterCount])
                        )
                    }
                    .buttonStyle(.plain)

                    Menu {
                        Button(role: .destructive) {
                            downloader.deleteAll(mangaID: group.id, context: context)
                        } label: {
                            Label(tr("Delete downloads"), systemImage: "trash")
                        }
                    } label: {
                        Image(systemName: "ellipsis")
                            .font(.body.weight(.semibold))
                            .foregroundStyle(.secondary)
                            .frame(width: 40, height: 40)
                            .contentShape(Rectangle())
                    }
                }
            }
        }
    }
}
