import Photos
import SwiftData
import SwiftUI
import UIKit
import VisionKit

struct ReaderView: View {
    let request: ReaderRequest

    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var context
    @AppStorage(SettingsKey.readerMode) private var modeRaw = ReaderMode.vertical.rawValue
    @AppStorage(SettingsKey.keepAwake) private var keepAwake = true
    @AppStorage(SettingsKey.tapZones) private var tapZones = true
    @AppStorage(SettingsKey.readerBackground) private var backgroundRaw = ReaderBackground.black.rawValue
    @AppStorage(SettingsKey.readerDim) private var dim = 0.0
    @AppStorage(SettingsKey.readerGap) private var pageGap = false
    @AppStorage(SettingsKey.readerTwoPages) private var twoPagesRaw = "auto"
    @AppStorage(SettingsKey.readerProgressBar) private var progressBar = true
    @AppStorage(SettingsKey.readerWidth) private var readerWidth = 900.0
    @AppStorage(SettingsKey.readerCrop) private var cropBorders = false
    @AppStorage(SettingsKey.readerSplit) private var splitWide = false
    @AppStorage(SettingsKey.readerSplitReverse) private var splitReverse = false
    @AppStorage(SettingsKey.readerAutoScrollSpeed) private var autoScrollSpeed = 90.0
    @AppStorage(SettingsKey.readerPreload) private var preloadCount = 5
    @AppStorage(SettingsKey.readerHideOnScroll) private var hideOnScroll = true
    @AppStorage(SettingsKey.readerSwipeToClose) private var swipeToClose = true
    // how far a page is pulled down (paged) or the chapter past its top (vertical), to close the reader
    @State private var pull: CGFloat = 0
    @State private var overscroll: CGFloat = 0
    @State private var showChapters = false
    // the page counter that shows for a moment after each page change
    @State private var pageFlash = false
    @State private var flashTask: Task<Void, Never>?
    // page lists of the next chapter, fetched near the end so it opens at once
    @State private var nextPages: [String: [URL]] = [:]
    @State private var preparingNext: String?
    // width / height of each loaded page, for pairing pages up and splitting wide ones
    @State private var aspects: [URL: CGFloat] = [:]
    // progress is written a moment after the page settles, not on every page
    @State private var saveTask: Task<Void, Never>?
    @State private var showSettings = false
    // in screen coordinates, the same space as the tap positions
    @State private var viewFrame: CGRect = .zero

    @State private var chapters: [Chapter]
    @State private var chapter: Chapter
    // the pages as the site lists them
    @State private var source: [URL] = []
    // the pages as shown: with the crop mark, and wide pages split in two halves
    @State private var pages: [URL] = []
    // for every shown page, the page of the site it comes from
    @State private var sourceIndex: [Int] = []
    @State private var layout = PageLayout(crop: false, split: false)
    // pages the reader set to stand alone in two-page mode, by their plain link
    @State private var standalone: Set<String> = []
    // pages where pairing was shifted by one page
    @State private var shifted: Set<Int> = []
    @State private var phase: Phase = .loading
    // page at the top (vertical) or on screen (paged)
    @State private var position: Int?
    @State private var reachedEnd = false
    @State private var showChrome = false
    @State private var autoScrolling = false
    // the slider is being dragged
    @State private var scrubbing = false
    // a page change made by the controls, which shouldn't hide them
    @State private var keepChrome = false
    @State private var toast: String?
    @State private var toastTask: Task<Void, Never>?

    enum Phase: Equatable {
        case loading
        case loaded
        case failed(String)
    }

    struct PageLayout: Equatable {
        var crop: Bool
        var split: Bool
    }

    init(request: ReaderRequest) {
        self.request = request
        _chapters = State(initialValue: request.chapters)
        _chapter = State(initialValue: request.chapter)
    }

    private var mode: ReaderMode {
        ReaderMode(rawValue: modeRaw) ?? .vertical
    }

    private var chapterIndex: Int? {
        chapters.firstIndex { $0.id == chapter.id }
    }

    private var nextChapter: Chapter? {
        guard let index = chapterIndex, index > 0 else { return nil }
        return chapters[index - 1]
    }

    private var previousChapter: Chapter? {
        guard let index = chapterIndex, index + 1 < chapters.count else { return nil }
        return chapters[index + 1]
    }

    // two pages side by side: by itself on a wide screen (an ipad in landscape), or always or never
    private var twoPages: Bool {
        guard mode != .vertical else { return false }
        switch twoPagesRaw {
        case "on": return true
        case "off": return false
        default: return viewFrame.width >= 1000 && viewFrame.width > viewFrame.height
        }
    }

    // crop and split are for paged mode, split only with one page on screen
    private var wantedLayout: PageLayout {
        let paged = mode != .vertical
        return PageLayout(crop: paged && cropBorders, split: paged && splitWide && !twoPages)
    }

    struct Spread: Hashable {
        var first: Int
        var second: Int?
    }

    // a two-page drawing, or a page the reader set apart
    private func isWide(_ index: Int) -> Bool {
        guard pages.indices.contains(index) else { return false }
        let url = pages[index]
        return standalone.contains(PageVariant.base(url).absoluteString) || (aspects[url] ?? 0.7) > 1.05
    }

    // the cover stands alone, then pages pair up. a wide page stands alone too.
    // shifting at a page flips whether it starts a pair, the pages after it follow.
    private var spreads: [Spread] {
        var result: [Spread] = []
        var index = 0
        while index < pages.count {
            var single = index == 0
            if shifted.contains(index) {
                single.toggle()
            }
            if single || isWide(index) || index + 1 >= pages.count || isWide(index + 1) {
                result.append(Spread(first: index))
                index += 1
            } else {
                result.append(Spread(first: index, second: index + 1))
                index += 2
            }
        }
        return result
    }

    private var currentPage: Int {
        min(max(position ?? 0, 0), max(pages.count - 1, 0))
    }

    // the page of the site on screen, what progress is saved by
    private var sourcePage: Int {
        guard !sourceIndex.isEmpty else { return currentPage }
        return sourceIndex[min(currentPage, sourceIndex.count - 1)]
    }

    private var currentSpread: Spread? {
        guard twoPages, let position, position < pages.count else { return nil }
        return spreads.first { $0.first == position || $0.second == position }
    }

    var body: some View {
        ZStack {
            (ReaderBackground(rawValue: backgroundRaw) ?? .black).color
                .ignoresSafeArea()

            content
                .offset(y: pull)
                .scaleEffect(1 - min(pull / 2000, 0.08))
                .environment(\.readerChromeVisible, chromeVisible)

            if pullAmount > 6 {
                pullHint
            }

            // software dimming, goes darker than the lowest screen brightness
            if dim > 0 {
                Color.black
                    .opacity(dim)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            if phase == .loaded && !chromeVisible {
                pageFeedback
                    .allowsHitTesting(false)
            }

            chrome
                .opacity(chromeVisible ? 1 : 0)
                .allowsHitTesting(chromeVisible)

            if !chromeVisible {
                controlsButton
            }

            if let toast {
                Text(toast)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 18)
                    .padding(.vertical, 11)
                    .glassEffect(.regular, in: Capsule())
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .padding(.top, 70)
                    .transition(.move(edge: .top).combined(with: .opacity))
                    .allowsHitTesting(false)
            }
        }
        .onGeometryChange(for: CGRect.self) { proxy in
            proxy.frame(in: .global)
        } action: { frame in
            viewFrame = frame
        }
        .sheet(isPresented: $showSettings) {
            ReaderSettingsSheet()
        }
        .sheet(isPresented: $showChapters) {
            ReaderChapterList(chapters: chapters, current: chapter.id, isRead: { id in
                context.progress(chapterID: id)?.completed == true
            }, pick: { target in
                if target.id != chapter.id {
                    go(to: target)
                }
            })
        }
        .onChange(of: keepAwake) { _, enabled in
            UIApplication.shared.isIdleTimerDisabled = enabled
        }
        .environment(\.colorScheme, .dark)
        .statusBarHidden(!chromeVisible)
        .persistentSystemOverlays(chromeVisible ? .automatic : .hidden)
        .task(id: chapter.id) {
            await load()
        }
        .onChange(of: position) { _, _ in
            // on the second page of a pair, show the pair
            if twoPages, let position, let spread = spreads.first(where: { $0.second == position }) {
                self.position = spread.first
                return
            }
            if keepChrome {
                keepChrome = false
            } else if showChrome, hideOnScroll, !scrubbing, phase == .loaded {
                withAnimation(.easeInOut(duration: 0.2)) {
                    showChrome = false
                }
            }
            scheduleSave()
            prefetchUpcomingPages()
            flashPageCounter()
            prepareNextChapter()
        }
        .onChange(of: wantedLayout) { _, _ in
            rebuild()
        }
        .onChange(of: modeRaw) { _, _ in
            autoScrolling = false
        }
        .background {
            keyboardShortcuts
        }
        .onAppear {
            UIApplication.shared.isIdleTimerDisabled = keepAwake
        }
        .onDisappear {
            UIApplication.shared.isIdleTimerDisabled = false
            autoScrolling = false
            saveTask?.cancel()
            saveProgress()
            try? context.save()
        }
    }

    @ViewBuilder
    private var content: some View {
        switch phase {
        case .loading:
            ProgressView()
                .controlSize(.large)
                .tint(.white)
        case .failed(let message):
            ErrorStateView(message: message) {
                Task { await load() }
            }
        case .loaded:
            if mode == .vertical {
                verticalReader
            } else {
                pagedReader
            }
        }
    }

    private var verticalReader: some View {
        ScrollView(.vertical) {
            LazyVStack(spacing: pageGap ? 12 : 0) {
                ForEach(pages.indices, id: \.self) { index in
                    ReaderPage(
                        url: pages[index],
                        index: index,
                        paged: false,
                        onTap: handleTap,
                        onSave: { url in savePage(url) },
                        onCopy: { url in copyPage(url) }
                    )
                }
                chapterEnd
                    .id(pages.count)
            }
            .background {
                AutoScroller(running: autoScrolling, speed: autoScrollSpeed) {
                    autoScrolling = false
                }
            }
            // on an ipad the pages keep a readable width instead of filling a wide screen
            .frame(maxWidth: UIDevice.current.userInterfaceIdiom == .pad ? CGFloat(readerWidth) : .infinity)
            .frame(maxWidth: .infinity)
            .scrollTargetLayout()
        }
        .scrollPosition(id: $position, anchor: .top)
        .scrollIndicators(.hidden)
        // pulled down past the first page and let go: close
        .onScrollGeometryChange(for: CGFloat.self) { geometry in
            min(max(0, -(geometry.contentOffset.y + geometry.contentInsets.top)), 200).rounded()
        } action: { _, value in
            if swipeToClose {
                overscroll = value
            }
        }
        .onScrollPhaseChange { old, new in
            if old == .interacting, new != .interacting, swipeToClose, overscroll >= Self.pullToClose {
                dismiss()
            }
        }
        .ignoresSafeArea()
        .contentShape(Rectangle())
        .onTapGesture(coordinateSpace: .global) { point in
            handleTap(point)
        }
        .id("vertical-" + chapter.id)
    }

    private var pagedReader: some View {
        ScrollView(.horizontal) {
            LazyHStack(spacing: 0) {
                if twoPages {
                    ForEach(spreads, id: \.first) { spread in
                        spreadView(spread)
                            .containerRelativeFrame([.horizontal, .vertical])
                            .environment(\.layoutDirection, .leftToRight)
                    }
                } else {
                    ForEach(pages.indices, id: \.self) { index in
                        page(index)
                            .containerRelativeFrame([.horizontal, .vertical])
                            .environment(\.layoutDirection, .leftToRight)
                    }
                }
                chapterEnd
                    .containerRelativeFrame([.horizontal, .vertical])
                    .environment(\.layoutDirection, .leftToRight)
                    .id(pages.count)
            }
            .scrollTargetLayout()
        }
        .scrollTargetBehavior(.paging)
        .scrollPosition(id: $position)
        .scrollIndicators(.hidden)
        // right-to-left paging is a mirrored scroll view
        .environment(\.layoutDirection, mode == .pagedRTL ? .rightToLeft : .leftToRight)
        .ignoresSafeArea()
        .environment(\.readerPull, swipeToClose ? pullHandler : nil)
        .id("paged-" + mode.rawValue + "-\(twoPages)-" + chapter.id)
    }

    private static let pullToClose: CGFloat = 110

    private var pullAmount: CGFloat {
        mode == .vertical ? overscroll : pull
    }

    // a page pulled down far enough, or flicked down, closes the reader
    private var pullHandler: ReaderPull {
        ReaderPull(
            changed: { distance in
                pull = distance
            },
            ended: { distance, velocity in
                if distance >= Self.pullToClose || (velocity > 900 && distance > 40) {
                    dismiss()
                } else {
                    withAnimation(.spring(duration: 0.3)) {
                        pull = 0
                    }
                }
            }
        )
    }

    private var pullHint: some View {
        let ready = pullAmount >= Self.pullToClose
        return Label(ready ? tr("Release to close") : tr("Pull down to close"), systemImage: ready ? "xmark" : "chevron.down")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .glassEffect(.regular, in: Capsule())
            .opacity(min(1, pullAmount / Self.pullToClose))
            .animation(.easeOut(duration: 0.15), value: ready)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .padding(.top, 54)
            .allowsHitTesting(false)
    }

    private func page(_ index: Int) -> some View {
        ReaderPage(url: pages[index], index: index, paged: true, onTap: handleTap) { url, aspect in
            recordAspect(url, aspect)
        }
    }

    // two pages sized to the same height and touching in the middle. in right-to-left mode
    // the first page sits on the right, like a printed manga.
    private func spreadView(_ spread: Spread) -> some View {
        GeometryReader { proxy in
            if let second = spread.second, pages.indices.contains(second) {
                let left = mode == .pagedRTL ? second : spread.first
                let right = mode == .pagedRTL ? spread.first : second
                let leftAspect = aspects[pages[left]] ?? 0.7
                let rightAspect = aspects[pages[right]] ?? 0.7
                let height = min(proxy.size.height, proxy.size.width / (leftAspect + rightAspect))
                HStack(spacing: 0) {
                    page(left)
                        .frame(width: height * leftAspect, height: height)
                    page(right)
                        .frame(width: height * rightAspect, height: height)
                }
                .frame(width: proxy.size.width, height: proxy.size.height)
            } else if pages.indices.contains(spread.first) {
                page(spread.first)
                    .frame(width: proxy.size.width, height: proxy.size.height)
            }
        }
    }

    // only two pages and splitting need the shapes, otherwise this would redraw the reader per page
    private func recordAspect(_ url: URL, _ aspect: CGFloat) {
        guard twoPages || layout.split else { return }
        if aspects[url] != aspect {
            aspects[url] = aspect
        }
        splitIfWide(url, aspect: aspect)
    }

    // a two-page drawing becomes its two halves, in reading order
    private func splitIfWide(_ url: URL, aspect: CGFloat) {
        guard layout.split, aspect > 1.05, PageVariant.half(url) == nil,
              let index = pages.firstIndex(of: url) else { return }
        let leftFirst = (mode != .pagedRTL) != splitReverse
        let first: PageHalf = leftFirst ? .left : .right
        let second: PageHalf = leftFirst ? .right : .left
        pages.replaceSubrange(index...index, with: [
            PageVariant.make(url, crop: layout.crop, half: first),
            PageVariant.make(url, crop: layout.crop, half: second),
        ])
        if sourceIndex.indices.contains(index) {
            sourceIndex.insert(sourceIndex[index], at: index)
        }
        if let position, index < position {
            keepChrome = true
            self.position = position + 1
        }
    }

    // the shown pages made again from the site's pages after a setting changed, on the same page
    private func rebuild() {
        let target = wantedLayout
        guard target != layout else { return }
        guard !source.isEmpty else {
            layout = target
            return
        }
        let atEnd = (position ?? 0) >= pages.count
        let keep = sourcePage
        layout = target
        pages = source.map { PageVariant.make($0, crop: target.crop, half: nil) }
        sourceIndex = Array(source.indices)
        keepChrome = true
        position = atEnd ? pages.count : min(keep, pages.count - 1)
    }

    // the pairs went out of step with the book: the pair on screen falls apart, or the page on
    // its own pairs up with the next one
    private func shiftPairs() {
        guard let spread = currentSpread else { return }
        let first = spread.first
        if shifted.contains(first) {
            shifted.remove(first)
        } else {
            shifted.insert(first)
        }
        keepChrome = true
        position = first
        flash(tr("Pairs shifted by one page"))
    }

    private func isStandalone(_ index: Int) -> Bool {
        guard pages.indices.contains(index) else { return false }
        return standalone.contains(PageVariant.base(pages[index]).absoluteString)
    }

    // a page set to stand alone in two-page mode, or paired again
    private func toggleStandalone(_ index: Int) {
        guard pages.indices.contains(index) else { return }
        let key = PageVariant.base(pages[index]).absoluteString
        if standalone.contains(key) {
            standalone.remove(key)
        } else {
            standalone.insert(key)
        }
        keepChrome = true
        position = index
    }

    // arrow keys, space and escape on an ipad keyboard
    private var keyboardShortcuts: some View {
        let forward = mode == .pagedRTL ? -1 : 1
        return Group {
            Button("") { turnPage(by: forward) }
                .keyboardShortcut(.rightArrow, modifiers: [])
            Button("") { turnPage(by: -forward) }
                .keyboardShortcut(.leftArrow, modifiers: [])
            Button("") { turnPage(by: 1) }
                .keyboardShortcut(.space, modifiers: [])
            Button("") { dismiss() }
                .keyboardShortcut(.escape, modifiers: [])
            Button("") { toggleTwoPages() }
                .keyboardShortcut("t", modifiers: [])
            Button("") { showChapters = true }
                .keyboardShortcut("c", modifiers: [])
            Button("") { toggleAutoScroll() }
                .keyboardShortcut("p", modifiers: [])
            Button("") { shiftPairs() }
                .keyboardShortcut("o", modifiers: [])
        }
        .opacity(0)
        .accessibilityHidden(true)
    }

    private func toggleTwoPages() {
        guard mode != .vertical else { return }
        keepChrome = true
        twoPagesRaw = twoPages ? "off" : "on"
    }

    private func toggleAutoScroll() {
        guard mode == .vertical, phase == .loaded else { return }
        autoScrolling.toggle()
        if autoScrolling {
            withAnimation(.easeInOut(duration: 0.2)) {
                showChrome = false
            }
        }
    }

    private var chapterEnd: some View {
        VStack(spacing: 18) {
            Image(systemName: "checkmark.circle.fill")
                .font(.system(size: 44))
                .foregroundStyle(.tint)
            Text(tr("End of {chapter}", ["chapter": chapter.name]))
                .font(.headline)
                .foregroundStyle(.white)

            if let next = nextChapter {
                Button {
                    go(to: next)
                } label: {
                    Label(tr("Next: {chapter}", ["chapter": next.name]), systemImage: "chevron.right.circle.fill")
                        .font(.headline)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                }
                .buttonStyle(.glassProminent)
            } else {
                Text(tr("You're all caught up."))
                    .font(.subheadline)
                    .foregroundStyle(.white.opacity(0.6))
            }

            Button(tr("Close")) {
                dismiss()
            }
            .buttonStyle(.glass)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 90)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .onTapGesture(coordinateSpace: .global) { point in
            handleTap(point)
        }
        .onAppear {
            reachedEnd = true
            saveProgress()
        }
    }

    // controls stay up while loading or failed so there is always a way out
    private var chromeVisible: Bool {
        showChrome || phase != .loaded
    }

    // a real uikit button: a swiftui one drawn over the zoomable page (a uikit view) loses the
    // touch to the page. a tap just next to it still lands in handleTap's corner check.
    private var controlsButton: some View {
        CornerControlsButton(label: tr("Show controls")) {
            toggleChrome()
        }
        .frame(width: 34, height: 34)
        .padding(.trailing, 14)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        .transition(.opacity)
    }

    private var chrome: some View {
        VStack(spacing: 0) {
            // on an ipad the bars stay a comfortable width in the middle instead of spanning the screen
            topBar
                .frame(maxWidth: 720)
            Spacer(minLength: 0)
            if phase == .loaded {
                bottomBar
                    .frame(maxWidth: 620)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
    }

    private var topBar: some View {
        GlassEffectContainer(spacing: 10) {
            HStack(spacing: 10) {
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.body.weight(.semibold))
                        .frame(width: 30, height: 30)
                }
                .buttonStyle(.glass)
                .buttonBorderShape(.circle)

                // the title opens the chapter list, everything else is in the menu
                Button {
                    showChapters = true
                } label: {
                    HStack(spacing: 8) {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(request.mangaTitle)
                                .font(.subheadline.weight(.semibold))
                                .lineLimit(1)
                            Text(chapter.name)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.down")
                            .font(.caption.weight(.bold))
                            .foregroundStyle(.secondary)
                    }
                    .padding(.horizontal, 18)
                    .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                    .contentShape(Capsule())
                    .glassEffect(.regular.interactive(), in: Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("Chapters"))

                pageMenu
            }
        }
    }

    // what can be done with the page on screen
    private var pageMenu: some View {
        Menu {
            if phase == .loaded, pages.indices.contains(currentPage), (position ?? 0) < pages.count {
                let url = pages[currentPage]
                Button {
                    savePage(url)
                } label: {
                    Label(tr("Save page to Photos"), systemImage: "square.and.arrow.down")
                }
                Button {
                    copyPage(url)
                } label: {
                    Label(tr("Copy page"), systemImage: "doc.on.doc")
                }
                if let spread = currentSpread {
                    Section {
                        ForEach([spread.first] + (spread.second.map { [$0] } ?? []), id: \.self) { index in
                            Button {
                                toggleStandalone(index)
                            } label: {
                                if isStandalone(index) {
                                    Label(tr("Pair page {n} again", ["n": index + 1]), systemImage: "book.pages")
                                } else {
                                    Label(tr("Show page {n} alone", ["n": index + 1]), systemImage: "rectangle.portrait")
                                }
                            }
                        }
                        Button {
                            shiftPairs()
                        } label: {
                            Label(tr("Shift pairs by one page"), systemImage: "arrow.left.arrow.right")
                        }
                    }
                }
            }
            Section {
                Button {
                    showChapters = true
                } label: {
                    Label(tr("Chapters"), systemImage: "list.bullet")
                }
                if mode != .vertical {
                    Button {
                        toggleTwoPages()
                    } label: {
                        Label(tr("Two pages"), systemImage: twoPages ? "checkmark" : "book.pages")
                    }
                }
                Button {
                    showSettings = true
                } label: {
                    Label(tr("Reader settings"), systemImage: "gearshape")
                }
                Button {
                    toggleChrome()
                } label: {
                    Label(tr("Hide controls"), systemImage: "eye.slash")
                }
            }
        } label: {
            Image(systemName: "ellipsis")
                .font(.body.weight(.semibold))
                .frame(width: 46, height: 46)
                .contentShape(Circle())
                .glassEffect(.regular.interactive(), in: Circle())
        }
        .accessibilityLabel(tr("Page"))
    }

    private var bottomBar: some View {
        HStack(spacing: 12) {
            Button {
                if let target = previousChapter {
                    go(to: target)
                }
            } label: {
                Image(systemName: "backward.end.fill")
                    .frame(width: 34, height: 34)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(previousChapter == nil)
            .opacity(previousChapter == nil ? 0.35 : 1)

            if mode == .vertical {
                Button {
                    toggleAutoScroll()
                } label: {
                    Image(systemName: autoScrolling ? "pause.fill" : "play.fill")
                        .frame(width: 34, height: 34)
                        .contentShape(Rectangle())
                        .contentTransition(.symbolEffect(.replace))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(autoScrolling ? tr("Stop auto scroll") : tr("Auto scroll"))
            }

            VStack(spacing: 2) {
                if pages.count > 1 {
                    Slider(
                        value: Binding(
                            get: { Double(currentPage) },
                            set: { position = Int($0.rounded()) }
                        ),
                        in: 0...Double(pages.count - 1),
                        step: 1,
                        onEditingChanged: { editing in
                            scrubbing = editing
                        }
                    )
                }
                Text("\(currentPage + 1) / \(pages.count)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }

            Button {
                if let target = nextChapter {
                    go(to: target)
                }
            } label: {
                Image(systemName: "forward.end.fill")
                    .frame(width: 34, height: 34)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(nextChapter == nil)
            .opacity(nextChapter == nil ? 0.35 : 1)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 30, style: .continuous))
    }

    // area around the controls button that counts as pressing it
    private static let controlsCorner = CGSize(width: 80, height: 70)

    // bottom-right corner shows the controls, the edges turn the page, the middle shows or hides the controls
    private func handleTap(_ point: CGPoint) {
        guard phase == .loaded, viewFrame.width > 0 else {
            return
        }
        if !chromeVisible,
           point.x > viewFrame.maxX - Self.controlsCorner.width,
           point.y > viewFrame.maxY - Self.controlsCorner.height {
            toggleChrome()
            return
        }
        let fraction = (point.x - viewFrame.minX) / viewFrame.width
        guard tapZones, fraction < 0.28 || fraction > 0.72 else {
            toggleChrome()
            return
        }
        let forward = mode == .pagedRTL ? -1 : 1
        turnPage(by: fraction < 0.28 ? -forward : forward)
    }

    // how far through the chapter, for the line along the bottom
    private var progressFraction: Double {
        guard !pages.isEmpty else { return 0 }
        if (position ?? 0) >= pages.count {
            return 1
        }
        return Double(currentPage + 1) / Double(pages.count)
    }

    // a thin progress line along the bottom and the page number for a moment after each turn
    private var pageFeedback: some View {
        VStack(spacing: 10) {
            Spacer()
            if pageFlash, (position ?? 0) < pages.count {
                Text("\(currentPage + 1) / \(pages.count)")
                    .font(.footnote.weight(.semibold).monospacedDigit())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .background(.black.opacity(0.6), in: Capsule())
                    .transition(.opacity)
            }
            if progressBar {
                GeometryReader { proxy in
                    Capsule()
                        .fill(.tint)
                        .frame(width: proxy.size.width * progressFraction, height: 3)
                        .animation(.easeOut(duration: 0.25), value: progressFraction)
                }
                .frame(height: 3)
            }
        }
        .padding(.bottom, progressBar ? 0 : 12)
        .ignoresSafeArea(.container, edges: .bottom)
    }

    private func flashPageCounter() {
        // the counter only gets in the way while the page glides by itself
        guard !autoScrolling else { return }
        flashTask?.cancel()
        withAnimation(.easeOut(duration: 0.15)) {
            pageFlash = true
        }
        flashTask = Task {
            try? await Task.sleep(for: .seconds(1.3))
            guard !Task.isCancelled else { return }
            withAnimation(.easeIn(duration: 0.3)) {
                pageFlash = false
            }
        }
    }

    private func flash(_ message: String) {
        toastTask?.cancel()
        withAnimation(.spring(duration: 0.35)) {
            toast = message
        }
        toastTask = Task {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.3)) {
                toast = nil
            }
        }
    }

    private func savePage(_ url: URL) {
        Task {
            guard let image = await ImageLoader.original(for: url) else {
                flash(tr("Couldn't load the page."))
                return
            }
            let status = await PHPhotoLibrary.requestAuthorization(for: .addOnly)
            guard status == .authorized || status == .limited else {
                flash(tr("Yomikaze may not add photos. You can allow it in the Settings app."))
                return
            }
            do {
                try await PHPhotoLibrary.shared().performChanges {
                    _ = PHAssetChangeRequest.creationRequestForAsset(from: image)
                }
                flash(tr("Saved to Photos"))
            } catch {
                AppLog.warn("saving a page to photos failed: \(error.localizedDescription)")
                flash(tr("Couldn't save the page."))
            }
        }
    }

    private func copyPage(_ url: URL) {
        Task {
            guard let image = await ImageLoader.original(for: url) else {
                flash(tr("Couldn't load the page."))
                return
            }
            UIPasteboard.general.image = image
            flash(tr("Page copied"))
        }
    }

    // close to the end, fetch the next chapter's page list and its first pages
    private func prepareNextChapter() {
        guard phase == .loaded, currentPage + 4 >= pages.count, let next = nextChapter else { return }
        if let urls = nextPages[next.id] {
            let first = Array(urls.prefix(2))
            Task.detached(priority: .utility) {
                for url in first {
                    _ = try? await ImageStore.shared.data(for: url)
                }
            }
            return
        }
        guard preparingNext != next.id, context.downloadedChapter(next.id) == nil else { return }
        guard LocalLibrary.isLocal(next.id) || NetworkMonitor.shared.isOnline else { return }
        preparingNext = next.id
        Task {
            if let urls = try? await WeebCentral.shared.pages(chapterID: next.id), !urls.isEmpty {
                nextPages[next.id] = urls
            }
            preparingNext = nil
        }
    }

    private func turnPage(by delta: Int) {
        if twoPages {
            let list = spreads
            let current = list.firstIndex { $0.first == position || $0.second == position } ?? list.count
            let index = max(current + delta, 0)
            let target = index < list.count ? list[index].first : pages.count
            guard target != position else { return }
            withAnimation(.easeInOut(duration: 0.25)) {
                position = target
            }
            return
        }
        // pages.count is the end of chapter page
        let target = min(max((position ?? 0) + delta, 0), pages.count)
        guard target != position else { return }
        withAnimation(.easeInOut(duration: 0.25)) {
            position = target
        }
    }

    private func toggleChrome() {
        // the controls coming up pause auto scroll, play carries on
        if !showChrome && autoScrolling {
            autoScrolling = false
        }
        withAnimation(.easeInOut(duration: 0.2)) {
            showChrome.toggle()
        }
    }

    private func go(to target: Chapter) {
        saveProgress()
        try? context.save()
        phase = .loading
        autoScrolling = false
        source = []
        pages = []
        sourceIndex = []
        shifted = []
        aspects = [:]
        position = nil
        reachedEnd = false
        chapter = target // restarts the .task(id:) above
    }

    // saving right away on every page made each page turn redraw every view that watches
    // the library, which is what made paging stutter
    private func scheduleSave() {
        saveTask?.cancel()
        saveTask = Task {
            try? await Task.sleep(for: .milliseconds(700))
            guard !Task.isCancelled else { return }
            saveProgress()
        }
    }

    // saved by the site's pages, so splitting wide pages doesn't move the place
    private func saveProgress() {
        guard phase == .loaded, !pages.isEmpty else { return }
        let finished = reachedEnd || (position ?? 0) >= pages.count - 1
        context.recordProgress(
            mangaID: request.mangaID,
            mangaTitle: request.mangaTitle,
            chapter: chapter,
            page: sourcePage,
            pageCount: max(source.count, 1),
            completed: finished
        )
    }

    private func prefetchUpcomingPages() {
        guard phase == .loaded else { return }
        let upcoming = Array(pages.dropFirst(currentPage + 1).prefix(max(preloadCount, 1)))
        guard !upcoming.isEmpty else { return }
        Task.detached(priority: .utility) {
            for url in upcoming {
                _ = try? await ImageStore.shared.data(for: url)
            }
        }
    }

    private func load() async {
        let target = chapter
        let mangaID = request.mangaID
        phase = .loading

        // opened from history, the chapter list may not be loaded yet
        if chapters.isEmpty {
            chapters = DiskCache.load([Chapter].self, name: DiskCache.chaptersName(mangaID)) ?? []
        }
        if chapters.isEmpty {
            Task {
                if let list = try? await WeebCentral.shared.chapters(mangaID: mangaID), !list.isEmpty {
                    chapters = list
                    DiskCache.save(list, name: DiskCache.chaptersName(mangaID))
                }
            }
        }

        do {
            let urls: [URL]
            if let download = context.downloadedChapter(target.id) {
                urls = download.pageURLs.compactMap { URL(string: $0) }
            } else if let ready = nextPages[target.id] {
                urls = ready
            } else {
                urls = try await WeebCentral.shared.pages(chapterID: target.id)
            }
            if Task.isCancelled || target.id != chapter.id {
                return
            }
            guard !urls.isEmpty else {
                throw SourceError.empty
            }

            var start = 0
            if let saved = context.progress(chapterID: target.id), !saved.completed {
                start = min(max(saved.page, 0), urls.count - 1)
            }
            let shape = wantedLayout
            reachedEnd = false
            layout = shape
            source = urls
            sourceIndex = Array(urls.indices)
            position = start
            pages = urls.map { PageVariant.make($0, crop: shape.crop, half: nil) }
            phase = .loaded
            saveProgress()
            prefetchUpcomingPages()
        } catch {
            if Task.isCancelled {
                return
            }
            AppLog.warn("chapter \(target.id) didn't open: \(error.localizedDescription)")
            if LocalLibrary.isLocal(target.id) || NetworkMonitor.shared.isOnline {
                phase = .failed(error.localizedDescription)
            } else {
                phase = .failed(tr("You're offline and this chapter isn't downloaded."))
            }
        }
    }
}

// scrolls the vertical reader by itself. swiftui can't move a scroll view a few points at a
// time, so this finds the uikit scroll view under it and moves that on every screen refresh.
// it waits while a finger is on the page.
struct AutoScroller: UIViewRepresentable {
    let running: Bool
    let speed: Double
    let onEnd: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        context.coordinator.anchor = view
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {
        let coordinator = context.coordinator
        coordinator.speed = speed
        coordinator.onEnd = onEnd
        if running {
            coordinator.start()
        } else {
            coordinator.stop()
        }
    }

    static func dismantleUIView(_ view: UIView, coordinator: Coordinator) {
        coordinator.stop()
    }

    @MainActor
    final class Coordinator: NSObject {
        weak var anchor: UIView?
        var speed: Double = 90
        var onEnd: () -> Void = {}
        private var link: CADisplayLink?
        private var lastTime: CFTimeInterval = 0
        // the exact position, uikit rounds the offset to whole pixels
        private var exact: CGFloat?

        func start() {
            guard link == nil else { return }
            lastTime = 0
            exact = nil
            let link = CADisplayLink(target: self, selector: #selector(step(_:)))
            link.add(to: .main, forMode: .common)
            self.link = link
        }

        func stop() {
            link?.invalidate()
            link = nil
        }

        private func scrollView() -> UIScrollView? {
            var view = anchor?.superview
            while let current = view {
                if let scroll = current as? UIScrollView {
                    return scroll
                }
                view = current.superview
            }
            return nil
        }

        @objc private func step(_ link: CADisplayLink) {
            let now = link.timestamp
            let previous = lastTime
            lastTime = now
            guard previous > 0, let scrollView = scrollView() else { return }
            if scrollView.isTracking || scrollView.isDragging || scrollView.isDecelerating {
                exact = nil
                return
            }
            let bottom = scrollView.contentSize.height - scrollView.bounds.height + scrollView.adjustedContentInset.bottom
            let current = scrollView.contentOffset.y
            if current >= bottom - 1 {
                stop()
                onEnd()
                return
            }
            // moved by hand since the last step
            if let known = exact, abs(known - current) > 2 {
                exact = nil
            }
            let elapsed = min(now - previous, 0.1)
            let next = min((exact ?? current) + CGFloat(speed * elapsed), bottom)
            exact = next
            scrollView.setContentOffset(CGPoint(x: scrollView.contentOffset.x, y: next), animated: false)
        }
    }
}

// every chapter, newest first, the current one marked and read ones dimmed
struct ReaderChapterList: View {
    let chapters: [Chapter]
    let current: String
    let isRead: (String) -> Bool
    let pick: (Chapter) -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                List(chapters) { item in
                    let isCurrent = item.id == current
                    let read = isRead(item.id)
                    Button {
                        pick(item)
                        dismiss()
                    } label: {
                        HStack(spacing: 12) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(item.name)
                                    .font(.body.weight(isCurrent ? .semibold : .regular))
                                    .foregroundStyle(read && !isCurrent ? Color.secondary : Color.primary)
                                if let date = item.date {
                                    Text(date, format: .dateTime.day().month(.abbreviated).year())
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                            }
                            Spacer(minLength: 8)
                            if isCurrent {
                                Image(systemName: "book.fill")
                                    .foregroundStyle(.tint)
                            } else if read {
                                Image(systemName: "checkmark")
                                    .font(.footnote.weight(.semibold))
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .id(item.id)
                    .listRowBackground(isCurrent ? Color.accentColor.opacity(0.15) : nil)
                }
                .onAppear {
                    proxy.scrollTo(current, anchor: .center)
                }
            }
            .navigationTitle(tr("Chapters"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("Done")) {
                        dismiss()
                    }
                }
            }
            .overlay {
                if chapters.isEmpty {
                    ProgressView()
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

struct ReaderPage: View {
    let url: URL
    let index: Int
    let paged: Bool
    let onTap: (CGPoint) -> Void
    // tells the reader the page's width / height once it is known
    var onAspect: ((URL, CGFloat) -> Void)? = nil
    // touch and hold in vertical mode
    var onSave: ((URL) -> Void)? = nil
    var onCopy: ((URL) -> Void)? = nil

    @AppStorage(SettingsKey.readerDoubleTapZoom) private var doubleTapZoom = true
    @AppStorage(SettingsKey.readerLiveText) private var liveTextSetting = true
    @Environment(\.readerPull) private var pull
    @Environment(\.readerChromeVisible) private var chromeVisible
    @State private var image: UIImage?
    // the link the image above belongs to, the reader can swap a page for its half
    @State private var shownURL: URL?
    // width / height, remembered so the layout doesn't jump when the image is released
    @State private var aspect: CGFloat = 0.7
    @State private var failed = false
    @State private var attempt = 0

    private struct LoadKey: Hashable {
        let url: URL
        let attempt: Int
    }

    var body: some View {
        sized
            .task(id: LoadKey(url: url, attempt: attempt)) {
                await load()
            }
            .onAppear {
                if image == nil, let cached = ImageLoader.cached(url) {
                    show(cached, for: url)
                }
            }
            .onChange(of: url) { _, newURL in
                failed = false
                if let cached = ImageLoader.cached(newURL) {
                    show(cached, for: newURL)
                } else {
                    image = nil
                    shownURL = nil
                }
            }
            .onDisappear {
                // free memory for pages that scrolled away, they come back from the cache
                image = nil
                shownURL = nil
            }
    }

    @ViewBuilder
    private var sized: some View {
        if paged {
            pageContent
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            pageContent
                .frame(maxWidth: .infinity)
                .aspectRatio(aspect, contentMode: .fit)
        }
    }

    @ViewBuilder
    private var pageContent: some View {
        if let image {
            if paged {
                ZoomableImage(
                    image: image,
                    doubleTapZoom: doubleTapZoom,
                    liveText: liveText,
                    liveTextButton: chromeVisible,
                    pull: pull,
                    onTap: onTap
                )
            } else if liveText {
                // touch and hold selects text here, saving and copying stay in the page menu
                Image(uiImage: image)
                    .resizable()
                    .scaledToFit()
                    .overlay {
                        LiveTextOverlay(image: image)
                    }
            } else {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFit()
                    .contextMenu {
                        if let onSave {
                            Button {
                                onSave(url)
                            } label: {
                                Label(tr("Save page to Photos"), systemImage: "square.and.arrow.down")
                            }
                        }
                        if let onCopy {
                            Button {
                                onCopy(url)
                            } label: {
                                Label(tr("Copy page"), systemImage: "doc.on.doc")
                            }
                        }
                    }
            }
        } else if failed {
            VStack(spacing: 12) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.title2)
                Text(tr("Page {n} couldn't be loaded", ["n": index + 1]))
                    .font(.footnote)
                Button(tr("Retry")) {
                    failed = false
                    attempt += 1
                }
                .buttonStyle(.glass)
            }
            .foregroundStyle(.white.opacity(0.8))
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            VStack(spacing: 10) {
                ProgressView()
                    .tint(.white)
                Text("\(index + 1)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.white.opacity(0.5))
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .onTapGesture(coordinateSpace: .global) { point in
                onTap(point)
            }
        }
    }

    private var liveText: Bool {
        liveTextSetting && ImageAnalyzer.isSupported
    }

    private func show(_ loaded: UIImage, for link: URL) {
        if loaded.size.height > 0 {
            aspect = loaded.size.width / loaded.size.height
            onAspect?(link, aspect)
        }
        image = loaded
        shownURL = link
    }

    private func load() async {
        let link = url
        if image != nil && shownURL == link {
            return
        }
        let loaded = await ImageLoader.image(for: link, maxWidth: 1500)
        if Task.isCancelled || link != url {
            return
        }
        if let loaded {
            show(loaded, for: link)
        } else {
            failed = true
        }
    }
}

// pinch to zoom in paged mode

struct ZoomableImage: UIViewRepresentable {
    let image: UIImage
    var doubleTapZoom: Bool = true
    var liveText: Bool = false
    // the live text button, only while the reader controls are up
    var liveTextButton: Bool = false
    var pull: ReaderPull? = nil
    let onTap: (CGPoint) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> UIScrollView {
        let scrollView = UIScrollView()
        scrollView.delegate = context.coordinator
        scrollView.minimumZoomScale = 1
        scrollView.maximumZoomScale = 4
        scrollView.bouncesZoom = true
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.backgroundColor = .clear

        let imageView = context.coordinator.imageView
        imageView.contentMode = .scaleAspectFit
        imageView.frame = scrollView.bounds
        imageView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        imageView.isUserInteractionEnabled = true
        imageView.addInteraction(context.coordinator.live.interaction)
        scrollView.addSubview(imageView)

        let pan = UIPanGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handlePan(_:)))
        pan.delegate = context.coordinator
        scrollView.addGestureRecognizer(pan)
        context.coordinator.pan = pan

        let singleTap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handleSingleTap(_:)))
        let doubleTap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.handleDoubleTap(_:)))
        doubleTap.numberOfTapsRequired = 2
        singleTap.require(toFail: doubleTap)
        scrollView.addGestureRecognizer(singleTap)
        scrollView.addGestureRecognizer(doubleTap)

        context.coordinator.scrollView = scrollView
        context.coordinator.doubleTap = doubleTap
        return scrollView
    }

    func updateUIView(_ scrollView: UIScrollView, context: Context) {
        context.coordinator.onTap = onTap
        context.coordinator.pull = pull
        // off, a single tap answers at once instead of waiting for a second one
        context.coordinator.doubleTap?.isEnabled = doubleTapZoom
        if context.coordinator.imageView.image !== image {
            context.coordinator.imageView.image = image
            scrollView.zoomScale = 1
        }
        context.coordinator.live.update(image, enabled: liveText, showButton: liveTextButton)
    }

    static func dismantleUIView(_ scrollView: UIScrollView, coordinator: Coordinator) {
        coordinator.live.update(nil, enabled: false, showButton: false)
    }

    @MainActor
    final class Coordinator: NSObject, UIScrollViewDelegate, UIGestureRecognizerDelegate {
        let imageView = UIImageView()
        let live = LiveText()
        weak var scrollView: UIScrollView?
        weak var doubleTap: UITapGestureRecognizer?
        weak var pan: UIPanGestureRecognizer?
        var onTap: ((CGPoint) -> Void)?
        var pull: ReaderPull?

        // a page that isn't zoomed in can be pulled down to close the reader
        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard recognizer === pan, let pan else { return true }
            guard pull != nil, let scrollView, scrollView.zoomScale <= 1.01 else { return false }
            let velocity = pan.velocity(in: scrollView)
            return velocity.y > 0 && velocity.y > abs(velocity.x) * 1.4
        }

        // the page turning scroll view waits until this is sure it isn't a pull down
        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            recognizer === pan && other is UIPanGestureRecognizer && other.view is UIScrollView
        }

        @objc func handlePan(_ recognizer: UIPanGestureRecognizer) {
            let distance = max(0, recognizer.translation(in: nil).y)
            switch recognizer.state {
            case .began, .changed:
                pull?.changed(distance)
            case .ended:
                pull?.ended(distance, recognizer.velocity(in: nil).y)
            default:
                pull?.ended(0, 0)
            }
        }

        func viewForZooming(in scrollView: UIScrollView) -> UIView? {
            imageView
        }

        @objc func handleSingleTap(_ recognizer: UITapGestureRecognizer) {
            // nil gives window coordinates, which are screen coordinates here
            onTap?(recognizer.location(in: nil))
        }

        @objc func handleDoubleTap(_ recognizer: UITapGestureRecognizer) {
            guard let scrollView else { return }
            if scrollView.zoomScale > 1.01 {
                scrollView.setZoomScale(1, animated: true)
            } else {
                let point = recognizer.location(in: imageView)
                let size = CGSize(width: scrollView.bounds.width / 2.5, height: scrollView.bounds.height / 2.5)
                let target = CGRect(
                    x: point.x - size.width / 2,
                    y: point.y - size.height / 2,
                    width: size.width,
                    height: size.height
                )
                scrollView.zoom(to: target, animated: true)
            }
        }
    }
}

// the small glass button in the corner that brings the reader controls up
struct CornerControlsButton: UIViewRepresentable {
    let label: String
    let action: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(action: action)
    }

    func makeUIView(context: Context) -> UIButton {
        // a small dim dot menu, it shouldn't catch the eye while reading
        var config = UIButton.Configuration.plain()
        config.image = UIImage(
            systemName: "ellipsis",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .bold)
        )
        config.baseForegroundColor = .white
        config.background.backgroundColor = UIColor.black.withAlphaComponent(0.5)
        config.cornerStyle = .capsule
        let coordinator = context.coordinator
        let button = UIButton(configuration: config, primaryAction: UIAction { _ in coordinator.action() })
        button.alpha = 0.55
        button.accessibilityLabel = label
        return button
    }

    func updateUIView(_ button: UIButton, context: Context) {
        context.coordinator.action = action
        button.accessibilityLabel = label
    }

    final class Coordinator {
        var action: () -> Void

        init(action: @escaping () -> Void) {
            self.action = action
        }
    }
}

// closing the reader by pulling a page down, handed to the pages of the paged reader
struct ReaderPull {
    var changed: (CGFloat) -> Void
    var ended: (_ distance: CGFloat, _ velocity: CGFloat) -> Void
}

extension EnvironmentValues {
    @Entry var readerPull: ReaderPull? = nil
    @Entry var readerChromeVisible: Bool = false
}

// live text: select, copy, look up or translate the text on a page
@MainActor
final class LiveText: NSObject, ImageAnalysisInteractionDelegate {
    private static let analyzer = ImageAnalyzer()

    let interaction = ImageAnalysisInteraction()
    private var task: Task<Void, Never>?
    private weak var image: UIImage?

    override init() {
        super.init()
        interaction.delegate = self
        interaction.preferredInteractionTypes = []
        interaction.isSupplementaryInterfaceHidden = true
        // above the reader's bottom bar
        interaction.supplementaryInterfaceContentInsets = UIEdgeInsets(top: 0, left: 0, bottom: 120, right: 8)
    }

    var hasAnalysis: Bool {
        interaction.analysis != nil
    }

    func update(_ image: UIImage?, enabled: Bool, showButton: Bool) {
        if interaction.isSupplementaryInterfaceHidden == showButton {
            interaction.setSupplementaryInterfaceHidden(!showButton, animated: true)
        }
        guard enabled, let image else {
            task?.cancel()
            task = nil
            self.image = nil
            interaction.analysis = nil
            interaction.preferredInteractionTypes = []
            return
        }
        if image === self.image {
            return
        }
        self.image = image
        task?.cancel()
        interaction.analysis = nil
        interaction.preferredInteractionTypes = []
        task = Task { [weak self] in
            // pages flicked past aren't worth reading
            try? await Task.sleep(for: .milliseconds(700))
            if Task.isCancelled {
                return
            }
            let configuration = ImageAnalyzer.Configuration([.text])
            let analysis = try? await Self.analyzer.analyze(image, configuration: configuration)
            guard !Task.isCancelled, let self, let analysis else { return }
            self.interaction.analysis = analysis
            self.interaction.preferredInteractionTypes = .automatic
        }
    }

    // only on text, so taps elsewhere still turn pages and bring up the controls
    func interaction(_ interaction: ImageAnalysisInteraction, shouldBeginAt point: CGPoint, for interactionType: ImageAnalysisInteraction.InteractionTypes) -> Bool {
        interaction.hasActiveTextSelection || interaction.hasInteractiveItem(at: point) || interaction.analysisHasText(at: point)
    }
}

// live text over a page of the vertical reader. it only takes touches on text, the rest go to the scroll view.
struct LiveTextOverlay: UIViewRepresentable {
    let image: UIImage

    func makeCoordinator() -> LiveText {
        LiveText()
    }

    func makeUIView(context: Context) -> LiveTextView {
        let view = LiveTextView()
        view.backgroundColor = .clear
        view.live = context.coordinator
        view.addInteraction(context.coordinator.interaction)
        return view
    }

    func updateUIView(_ view: LiveTextView, context: Context) {
        context.coordinator.update(image, enabled: true, showButton: false)
    }

    static func dismantleUIView(_ view: LiveTextView, coordinator: LiveText) {
        coordinator.update(nil, enabled: false, showButton: false)
    }

    final class LiveTextView: UIView {
        weak var live: LiveText?

        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
            guard let live, live.hasAnalysis else { return nil }
            let interaction = live.interaction
            guard interaction.hasActiveTextSelection
                    || interaction.hasInteractiveItem(at: point)
                    || interaction.analysisHasText(at: point) else { return nil }
            return super.hitTest(point, with: event)
        }
    }
}
