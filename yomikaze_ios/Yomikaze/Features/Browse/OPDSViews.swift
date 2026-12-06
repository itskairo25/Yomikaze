import SwiftUI

// one screen of an opds catalog
struct OPDSRoute: Hashable, Identifiable {
    var server: OPDSServer
    var url: URL
    var title: String
    // the entry that led here, its cover and summary describe the series
    var info: OPDSEntry? = nil

    var id: String {
        server.id + url.absoluteString
    }

    static func root(_ server: OPDSServer) -> OPDSRoute? {
        guard let url = server.rootURL else { return nil }
        return OPDSRoute(server: server, url: url, title: server.name)
    }
}

struct OPDSCatalogView: View {
    let route: OPDSRoute

    @Environment(AppRouter.self) private var router
    @State private var feed: OPDSFeed?
    @State private var errorMessage: String?
    @State private var loadingMore = false
    @State private var series: MangaSummary?
    @State private var query = ""
    @State private var searchRoute: OPDSRoute?
    @State private var searching = false

    var body: some View {
        Group {
            if let feed, let series, feed.folders.isEmpty {
                // a feed of books is a series
                MangaDetailView(manga: series)
            } else if let feed {
                catalog(feed)
            } else if let errorMessage {
                ErrorStateView(message: errorMessage) {
                    Task { await load() }
                }
                .navigationTitle(route.title)
            } else {
                ProgressView()
                    .controlSize(.large)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .navigationTitle(route.title)
            }
        }
        .navigationDestination(item: $searchRoute) { found in
            OPDSCatalogView(route: found)
        }
        .task {
            if feed == nil {
                await load()
            }
        }
    }

    @ViewBuilder
    private func catalog(_ feed: OPDSFeed) -> some View {
        let list = List {
            if let series, !feed.books.isEmpty {
                Section {
                    NavigationLink(value: series) {
                        Label(tr("Open as series"), systemImage: "books.vertical.fill")
                    }
                }
            }
            Section {
                ForEach(Array(feed.entries.enumerated()), id: \.offset) { _, entry in
                    if entry.isBook {
                        Button {
                            read(entry, in: feed)
                        } label: {
                            row(entry, icon: "book.closed.fill")
                        }
                        .buttonStyle(.plain)
                    } else if let url = entry.navigation?.url {
                        NavigationLink(value: OPDSRoute(server: route.server, url: url, title: entry.title, info: entry)) {
                            row(entry, icon: "folder.fill")
                        }
                    }
                }
                if feed.next != nil {
                    HStack {
                        Spacer()
                        ProgressView()
                        Spacer()
                    }
                    .onAppear {
                        Task { await loadMore() }
                    }
                }
            } footer: {
                if feed.entries.isEmpty {
                    Text(tr("Nothing here."))
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background {
            AmbientBackground()
        }
        .navigationTitle(feed.title.isEmpty ? route.title : feed.title)
        .refreshable {
            await load()
        }

        if feed.search != nil {
            list
                .searchable(text: $query, prompt: tr("Search {name}", ["name": route.server.name]))
                .onSubmit(of: .search) {
                    Task { await search(feed) }
                }
        } else {
            list
        }
    }

    private func row(_ entry: OPDSEntry, icon: String) -> some View {
        HStack(spacing: 12) {
            Group {
                if let thumbnail = entry.thumbnail, let url = URL(string: thumbnail) {
                    Color.clear
                        .overlay {
                            RemoteImage(url: url, maxWidth: 200)
                        }
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                } else {
                    Image(systemName: icon)
                        .font(.title3)
                        .foregroundStyle(.tint)
                }
            }
            .frame(width: 40, height: 58)

            VStack(alignment: .leading, spacing: 3) {
                Text(entry.title)
                    .font(.body.weight(.medium))
                    .foregroundStyle(.primary)
                    .lineLimit(2)
                let detail = entry.authors.isEmpty ? entry.summary : entry.authors.joined(separator: ", ")
                if !detail.isEmpty {
                    Text(detail)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
            }
            Spacer(minLength: 0)
            if entry.isBook {
                Image(systemName: "play.fill")
                    .font(.caption)
                    .foregroundStyle(.tint)
            }
        }
        .contentShape(Rectangle())
    }

    // opens the book in the reader, the other books of the page are its chapters
    private func read(_ entry: OPDSEntry, in feed: OPDSFeed) {
        let summary = series ?? OPDS.register(feed, url: route.url, server: route.server, info: route.info)
        series = summary
        let chapters = feed.books.reversed().map { book in
            Chapter(id: OPDS.bookID(server: route.server.id, entry: book), name: book.title, date: book.updated)
        }
        let target = OPDS.bookID(server: route.server.id, entry: entry)
        guard let chapter = chapters.first(where: { $0.id == target }) else { return }
        router.open(chapter, in: chapters, mangaID: summary.id, mangaTitle: summary.title)
    }

    private func load() async {
        errorMessage = nil
        do {
            let loaded = try await OPDS.feed(route.url)
            if !loaded.books.isEmpty {
                series = OPDS.register(loaded, url: route.url, server: route.server, info: route.info)
            }
            feed = loaded
        } catch {
            if feed == nil {
                errorMessage = error.localizedDescription
            }
        }
    }

    private func loadMore() async {
        guard !loadingMore, var current = feed, let next = current.next else { return }
        loadingMore = true
        defer { loadingMore = false }
        guard let page = try? await OPDS.feed(next) else { return }
        current.entries += page.entries
        current.links = current.links.filter { $0.rel != "next" } + page.links.filter { $0.rel == "next" }
        if !current.books.isEmpty {
            series = OPDS.register(current, url: route.url, server: route.server, info: route.info)
        }
        feed = current
    }

    private func search(_ feed: OPDSFeed) async {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !term.isEmpty, !searching else { return }
        searching = true
        defer { searching = false }
        if let url = await OPDS.searchURL(feed, query: term) {
            searchRoute = OPDSRoute(server: route.server, url: url, title: term)
        }
    }
}

// settings: the servers
struct OPDSSourcesView: View {
    @State private var servers = OPDS.servers
    @State private var editing: OPDSServer?
    @State private var adding = false

    var body: some View {
        Form {
            Section {
                ForEach(servers) { server in
                    Button {
                        editing = server
                    } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "server.rack")
                                .foregroundStyle(.tint)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(server.name)
                                    .foregroundStyle(.primary)
                                Text(server.host)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                .onDelete { offsets in
                    for index in offsets {
                        OPDS.remove(servers[index])
                    }
                    servers = OPDS.servers
                }
                Button {
                    adding = true
                } label: {
                    Label(tr("Add a server"), systemImage: "plus")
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
        .sheet(item: $editing, onDismiss: reload) { server in
            OPDSServerEditor(server: server)
        }
        .sheet(isPresented: $adding, onDismiss: reload) {
            OPDSServerEditor(server: nil)
        }
    }

    private func reload() {
        servers = OPDS.servers
    }
}

struct OPDSServerEditor: View {
    let original: OPDSServer?

    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var address: String
    @State private var username: String
    @State private var password: String
    @State private var testing = false
    @State private var testOK: Bool?
    @State private var testMessage = ""
    @State private var confirmRemove = false

    init(server: OPDSServer?) {
        original = server
        _name = State(initialValue: server?.name ?? "")
        _address = State(initialValue: server?.url ?? "")
        _username = State(initialValue: server?.username ?? "")
        _password = State(initialValue: server.map { OPDS.password($0) } ?? "")
    }

    private var url: URL? {
        let trimmed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: trimmed), let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https", url.host() != nil else { return nil }
        return url
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(tr("Name"), text: $name)
                    TextField("http://192.168.1.10:25600/opds/v1.2/catalog", text: $address)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                } header: {
                    Text(tr("Server"))
                } footer: {
                    Text(tr("The address of the OPDS catalog. Komga: …/opds/v1.2/catalog, Kavita: …/api/opds/your-api-key, Calibre-Web: …/opds, Suwayomi: …/api/opds/v1.2"))
                }

                Section {
                    TextField(tr("Username"), text: $username)
                        .textContentType(.username)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    SecureField(tr("Password"), text: $password)
                        .textContentType(.password)
                } header: {
                    Text(tr("Sign in"))
                } footer: {
                    Text(tr("Leave it empty if the server doesn't ask for one. The password is kept in the iOS keychain."))
                }

                Section {
                    Button {
                        Task { await test() }
                    } label: {
                        HStack {
                            Text(tr("Test connection"))
                            Spacer()
                            if testing {
                                ProgressView()
                            } else if let testOK {
                                Image(systemName: testOK ? "checkmark.circle.fill" : "xmark.octagon.fill")
                                    .foregroundStyle(testOK ? .green : .red)
                            }
                        }
                    }
                    .disabled(url == nil || testing)
                    if !testMessage.isEmpty {
                        Text(testMessage)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }

                if original != nil {
                    Section {
                        Button(tr("Remove server"), role: .destructive) {
                            confirmRemove = true
                        }
                    }
                }
            }
            .navigationTitle(original == nil ? tr("Add a server") : tr("Edit server"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("Cancel")) {
                        dismiss()
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("Save")) {
                        save()
                    }
                    .disabled(url == nil)
                }
            }
            .confirmationDialog(tr("Remove this server?"), isPresented: $confirmRemove, titleVisibility: .visible) {
                Button(tr("Remove server"), role: .destructive) {
                    if let original {
                        OPDS.remove(original)
                    }
                    dismiss()
                }
            } message: {
                Text(tr("Series from it stay in your library, but can't be opened until the server is added again."))
            }
        }
    }

    private func save() {
        guard let url else { return }
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let server = OPDSServer(
            id: original?.id ?? OPDS.newID(),
            name: trimmedName.isEmpty ? (url.host() ?? "OPDS") : trimmedName,
            url: url.absoluteString,
            username: username.trimmingCharacters(in: .whitespacesAndNewlines)
        )
        OPDS.save(server, password: password)
        dismiss()
    }

    private func test() async {
        guard let url else { return }
        testing = true
        testOK = nil
        testMessage = ""
        defer { testing = false }
        do {
            let user = username.trimmingCharacters(in: .whitespacesAndNewlines)
            let feed = try await OPDS.feed(url, authorization: OPDS.basic(user, password) ?? "")
            testOK = true
            testMessage = tr("Connected: {title}", ["title": feed.title.isEmpty ? (url.host() ?? "") : feed.title])
        } catch {
            testOK = false
            testMessage = error.localizedDescription
        }
    }
}

// the source menu of browse
struct OPDSSourcesMenu: View {
    @Binding var open: OPDSRoute?
    @Binding var openSource: SourceRoute?
    @State private var servers: [OPDSServer] = []
    @State private var sources: [InstalledSource] = []
    @State private var managing = false

    var body: some View {
        Menu {
            Section(tr("Your sources")) {
                ForEach(sources) { source in
                    Button {
                        openSource = SourceRoute(sourceID: source.id)
                    } label: {
                        Label(source.name, systemImage: "puzzlepiece.extension")
                    }
                }
            }
            Section(tr("Your servers")) {
                ForEach(servers) { server in
                    Button {
                        open = OPDSRoute.root(server)
                    } label: {
                        Label(server.name, systemImage: "server.rack")
                    }
                }
            }
            Button {
                managing = true
            } label: {
                Label(servers.isEmpty && sources.isEmpty ? tr("Add sources") : tr("Manage sources"), systemImage: servers.isEmpty && sources.isEmpty ? "plus" : "slider.horizontal.3")
            }
        } label: {
            Image(systemName: "puzzlepiece.extension")
        }
        .accessibilityLabel(tr("Sources"))
        .onAppear {
            servers = OPDS.servers
            sources = SourceManager.installed
        }
        .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in
            let current = OPDS.servers
            if current != servers {
                servers = current
            }
        }
        .sheet(isPresented: $managing, onDismiss: {
            servers = OPDS.servers
            sources = SourceManager.installed
        }) {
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
}
