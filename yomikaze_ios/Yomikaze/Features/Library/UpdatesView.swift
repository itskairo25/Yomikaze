import SwiftData
import SwiftUI

// new chapters of the library, newest first, grouped by day
struct UpdatesView: View {
    // the library, what a check looks at
    let series: [(id: String, title: String)]

    @Environment(AppRouter.self) private var router
    @Environment(\.modelContext) private var context
    @Query(filter: #Predicate<ChapterProgress> { $0.completed }) private var finished: [ChapterProgress]
    @Query private var downloads: [DownloadedChapter]
    // entries found after this get the "new" dot, it's fixed when the page opens
    @State private var highlightAfter: Date?
    @State private var openSeries: MangaSummary?
    @State private var confirmClear = false

    private let feed = FeedStore.shared
    private let network = NetworkMonitor.shared
    private let downloader = DownloadManager.shared

    private struct Day: Identifiable {
        let id: String
        var entries: [FeedEntry]
    }

    private var days: [Day] {
        let sorted = feed.entries.sorted { $0.when > $1.when }
        var result: [Day] = []
        for entry in sorted {
            let label = Self.dayLabel(entry.when)
            if result.last?.id == label {
                result[result.count - 1].entries.append(entry)
            } else {
                result.append(Day(id: label, entries: [entry]))
            }
        }
        return result
    }

    private static func dayLabel(_ date: Date) -> String {
        let calendar = Calendar.current
        if calendar.isDateInToday(date) {
            return tr("Today")
        }
        if calendar.isDateInYesterday(date) {
            return tr("Yesterday")
        }
        if calendar.isDate(date, equalTo: Date(), toGranularity: .year) {
            return date.formatted(.dateTime.month(.wide).day())
        }
        return date.formatted(.dateTime.year().month(.wide).day())
    }

    private var statusLine: String {
        if feed.isChecking {
            return tr("Checking {done} of {total}…", ["done": feed.done, "total": feed.total])
        }
        if let checked = feed.checkedAt {
            return tr("New chapters of your library. Last checked {time}.", ["time": checked.formatted(.relative(presentation: .named))])
        }
        return tr("New chapters of your library show up here.")
    }

    var body: some View {
        let read = Set(finished.map(\.chapterID))
        let downloaded = Set(downloads.map(\.chapterID))
        let highlight = highlightAfter ?? .distantFuture

        List {
            Section {
                Text(statusLine)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .listRowBackground(Color.clear)
            }

            if feed.entries.isEmpty {
                Section {
                    ContentUnavailableView {
                        Label(tr("No updates yet"), systemImage: "bell")
                    } description: {
                        Text(series.isEmpty
                            ? tr("Add series to your library and their new chapters will be listed here.")
                            : tr("Yomikaze looks for new chapters every few hours while it's open. The first check only notes where each series is."))
                    }
                    .listRowBackground(Color.clear)
                }
            }

            ForEach(days) { day in
                Section(day.id) {
                    ForEach(day.entries) { entry in
                        row(
                            entry,
                            isRead: read.contains(entry.chapter.id),
                            isNew: entry.foundAt > highlight,
                            isDownloaded: downloaded.contains(entry.chapter.id)
                        )
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background {
            AmbientBackground()
        }
        .navigationTitle(tr("Updates"))
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                if feed.isChecking {
                    ProgressView()
                } else {
                    Button {
                        highlightAfter = feed.seenAt
                        Task { await feed.check(series: series) }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .disabled(!network.isOnline || series.isEmpty)
                    .accessibilityLabel(tr("Check now"))
                }
            }
            if !feed.entries.isEmpty {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button(role: .destructive) {
                            confirmClear = true
                        } label: {
                            Label(tr("Clear updates"), systemImage: "trash")
                        }
                    } label: {
                        Image(systemName: "ellipsis")
                    }
                }
            }
        }
        .confirmationDialog(tr("Clear updates"), isPresented: $confirmClear, titleVisibility: .visible) {
            Button(tr("Clear updates"), role: .destructive) {
                feed.clear()
            }
        } message: {
            Text(tr("The list is emptied. Your library and reading progress stay as they are."))
        }
        .navigationDestination(item: $openSeries) { manga in
            MangaDetailView(manga: manga)
        }
        .refreshable {
            highlightAfter = feed.seenAt
            await feed.check(series: series)
        }
        .onAppear {
            if highlightAfter == nil {
                highlightAfter = feed.seenAt
            }
            feed.markSeen()
        }
        .onChange(of: feed.isChecking) { _, checking in
            if !checking {
                feed.markSeen()
            }
        }
    }

    private func row(_ entry: FeedEntry, isRead: Bool, isNew: Bool, isDownloaded: Bool) -> some View {
        Button {
            open(entry)
        } label: {
            HStack(spacing: 12) {
                CoverView(mangaID: entry.mangaID, cornerRadius: 8, small: true)
                    .frame(width: 42)
                VStack(alignment: .leading, spacing: 3) {
                    Text(entry.title)
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                    Text(entry.chapter.name)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                .opacity(isRead ? 0.5 : 1)
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 4) {
                    Text(entry.when.formatted(.relative(presentation: .named)))
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                    if isRead {
                        Image(systemName: "checkmark")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.secondary)
                    } else if isNew {
                        Circle()
                            .fill(.tint)
                            .frame(width: 8, height: 8)
                    } else if isDownloaded {
                        Image(systemName: "arrow.down.circle.fill")
                            .font(.caption)
                            .foregroundStyle(.tint)
                    }
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button {
                open(entry)
            } label: {
                Label(tr("Read"), systemImage: "play.fill")
            }
            Button {
                openSeries = MangaSummary(id: entry.mangaID, title: entry.title)
            } label: {
                Label(tr("Open series"), systemImage: "book")
            }
            Button {
                setRead(!isRead, entry: entry)
            } label: {
                Label(isRead ? tr("Mark as unread") : tr("Mark as read"), systemImage: isRead ? "circle" : "checkmark.circle")
            }
            if !isDownloaded && !downloader.isBusy(entry.chapter.id) {
                Button {
                    downloader.download(entry.chapter, mangaID: entry.mangaID, mangaTitle: entry.title, context: context)
                } label: {
                    Label(tr("Download"), systemImage: "arrow.down.circle")
                }
            }
        }
    }

    private func open(_ entry: FeedEntry) {
        let chapters = DiskCache.load([Chapter].self, name: DiskCache.chaptersName(entry.mangaID)) ?? []
        router.open(entry.chapter, in: chapters, mangaID: entry.mangaID, mangaTitle: entry.title)
    }

    private func setRead(_ read: Bool, entry: FeedEntry) {
        if let existing = context.progress(chapterID: entry.chapter.id) {
            if read {
                existing.completed = true
            } else {
                context.delete(existing)
            }
        } else if read {
            context.insert(ChapterProgress(
                chapterID: entry.chapter.id,
                mangaID: entry.mangaID,
                chapterName: entry.chapter.name,
                page: 0,
                pageCount: 0,
                completed: true
            ))
        }
        try? context.save()
        AniListSync.changed(entry.mangaID)
    }
}

// the bell in the library's toolbar, with the number of new chapters
struct UpdatesBellLabel: View {
    let count: Int

    var body: some View {
        Image(systemName: count > 0 ? "bell.badge" : "bell")
            .symbolRenderingMode(count > 0 ? SymbolRenderingMode.multicolor : SymbolRenderingMode.monochrome)
            .accessibilityLabel(count > 0 ? tr("Updates: {n} new chapters", ["n": count]) : tr("Updates"))
    }
}
