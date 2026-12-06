import SwiftUI

// browse lists the sources you installed from source lists and your own servers.
// nothing is built in: with no source yet it points to where sources are added.
struct BrowseView: View {
    @Environment(AppRouter.self) private var router
    @Namespace private var zoomNamespace
    @State private var sources = SourceManager.installed
    @State private var servers = OPDS.servers
    @State private var managing = false

    var body: some View {
        Group {
            if sources.isEmpty && servers.isEmpty {
                NoSourcesView()
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 26) {
                        if !sources.isEmpty {
                            VStack(alignment: .leading, spacing: 12) {
                                sectionTitle(tr("Your sources"), icon: "puzzlepiece.extension.fill")
                                ForEach(sources) { source in
                                    NavigationLink(value: SourceRoute(sourceID: source.id)) {
                                        sourceCard(source)
                                    }
                                    .buttonStyle(.plain)
                                    .matchedTransitionSource(id: SourceRoute(sourceID: source.id), in: zoomNamespace)
                                }
                            }
                        }
                        if !servers.isEmpty {
                            VStack(alignment: .leading, spacing: 12) {
                                sectionTitle(tr("Your own servers"), icon: "server.rack")
                                ForEach(servers) { server in
                                    if let route = OPDSRoute.root(server) {
                                        NavigationLink(value: route) {
                                            card(title: server.name, subtitle: server.host) {
                                                Image(systemName: "server.rack")
                                                    .font(.title2)
                                                    .foregroundStyle(.tint)
                                                    .frame(width: 52, height: 52)
                                                    .background(Color.accentColor.opacity(0.16), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                                            }
                                        }
                                        .buttonStyle(.plain)
                                        .matchedTransitionSource(id: route, in: zoomNamespace)
                                    }
                                }
                            }
                        }
                    }
                    .padding(.horizontal, 20)
                    .padding(.top, 8)
                    .padding(.bottom, 28)
                }
            }
        }
        .background {
            AmbientBackground()
        }
        .navigationTitle(tr("Browse"))
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    managing = true
                } label: {
                    Image(systemName: "slider.horizontal.3")
                }
                .accessibilityLabel(tr("Manage sources"))
                .tourAnchor("sources-button")
            }
            ProfileToolbarItem()
        }
        .sheet(isPresented: $managing, onDismiss: refresh) {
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
        .navigationDestination(for: MangaSummary.self) { manga in
            MangaDetailView(manga: manga)
                .navigationTransition(.zoom(sourceID: manga.id, in: zoomNamespace))
        }
        .navigationDestination(for: OPDSRoute.self) { route in
            OPDSCatalogView(route: route)
                .navigationTransition(.zoom(sourceID: route, in: zoomNamespace))
        }
        .navigationDestination(for: SourceRoute.self) { route in
            SourceCatalogView(route: route)
                .navigationTransition(.zoom(sourceID: route, in: zoomNamespace))
        }
        .environment(\.zoomNamespace, zoomNamespace)
        .onAppear(perform: refresh)
        .onReceive(NotificationCenter.default.publisher(for: SourceManager.changed)) { _ in
            refresh()
        }
        .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in
            let current = OPDS.servers
            if current != servers {
                servers = current
            }
        }
    }

    private func refresh() {
        sources = SourceManager.installed
        servers = OPDS.servers
    }

    private func sectionTitle(_ text: String, icon: String) -> some View {
        Label(text, systemImage: icon)
            .font(.title3.weight(.bold))
            .labelStyle(SectionLabelStyle())
    }

    private func sourceCard(_ source: InstalledSource) -> some View {
        let languages = source.languages.prefix(4).map { $0.uppercased() }.joined(separator: " · ")
        return card(title: source.name, subtitle: languages.isEmpty ? "v\(source.version)" : "\(languages)  ·  v\(source.version)") {
            SourceIcon(installedID: source.id, size: 52)
                .shadow(color: .black.opacity(0.25), radius: 6, y: 3)
        }
    }

    private func card<Icon: View>(title: String, subtitle: String, @ViewBuilder icon: () -> Icon) -> some View {
        HStack(spacing: 14) {
            icon()
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(.headline)
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                Text(subtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            Image(systemName: "chevron.right")
                .font(.footnote.weight(.bold))
                .foregroundStyle(.tertiary)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22))
        .contentShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
}

// the section icon in the accent color, a little apart from the title
struct SectionLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.icon
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.tint)
            configuration.title
        }
    }
}


struct RankedCard: View {
    let manga: MangaSummary
    let rank: Int

    var body: some View {
        HStack(alignment: .bottom, spacing: 2) {
            Text("\(rank)")
                .font(.system(size: 64, weight: .heavy, design: .rounded))
                .foregroundStyle(.tint)
                .opacity(0.85)
                .padding(.bottom, 38)

            VStack(alignment: .leading, spacing: 6) {
                CoverView(mangaID: manga.id, cornerRadius: 14)
                    .zoomSource(id: manga.id)
                    .frame(width: 118)
                Text(manga.title)
                    .font(.footnote.weight(.semibold))
                    .lineLimit(1)
                Text(manga.latestChapter ?? manga.metaLine)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .frame(width: 118, alignment: .leading)
        }
        .contentShape(Rectangle())
    }
}

struct BrowseCard: View {
    let manga: MangaSummary

    private var badge: String? {
        if let chapter = manga.latestChapter, !chapter.isEmpty {
            return chapter
                .replacingOccurrences(of: "Chapter", with: "Ch.")
                .replacingOccurrences(of: "Episode", with: "Ep.")
        }
        if let type = manga.type, !type.isEmpty {
            return type
        }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            CoverView(mangaID: manga.id)
                .zoomSource(id: manga.id)
                .overlay(alignment: .bottomLeading) {
                    if let badge {
                        Text(badge)
                            .font(.caption2.weight(.bold))
                            .foregroundStyle(.white)
                            .lineLimit(1)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Color.black.opacity(0.62), in: Capsule())
                            .padding(6)
                    }
                }
            Text(manga.title)
                .font(.footnote.weight(.semibold))
                .lineLimit(2, reservesSpace: true)
                .multilineTextAlignment(.leading)
            if let status = manga.status, !status.isEmpty {
                Text(status)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            } else if let date = manga.updatedAt {
                Text(date.formatted(.relative(presentation: .named)))
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
    }
}

struct HeroCard: View {
    let manga: MangaSummary
    var caption: String = tr("HOT RIGHT NOW")

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            BlurredCover(mangaID: manga.id)
                .overlay(Color.black.opacity(0.38))

            HStack(alignment: .bottom, spacing: 16) {
                CoverView(mangaID: manga.id, cornerRadius: 12)
                    .zoomSource(id: manga.id, cornerRadius: 12)
                    .frame(width: 108)

                VStack(alignment: .leading, spacing: 6) {
                    Text(caption)
                        .font(.caption2.weight(.bold))
                        .tracking(1.2)
                        .foregroundStyle(.white.opacity(0.75))
                    Text(manga.title)
                        .font(.title3.weight(.bold))
                        .foregroundStyle(.white)
                        .lineLimit(3)
                        .multilineTextAlignment(.leading)
                    let line = manga.latestChapter ?? manga.metaLine
                    if !line.isEmpty {
                        Text(line)
                            .font(.footnote)
                            .foregroundStyle(.white.opacity(0.8))
                            .lineLimit(1)
                    }
                    Label(tr("Open"), systemImage: "book.fill")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .glassEffect(.regular, in: Capsule())
                        .padding(.top, 4)
                }
                Spacer(minLength: 0)
            }
            .padding(16)
        }
        .frame(height: 216)
        .clipShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
        // otherwise the oversized backdrop also catches taps above and below the card
        .contentShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
    }
}
