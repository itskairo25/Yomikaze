import SwiftUI

// add new releases at the top
enum Changelog {
    struct Release: Identifiable {
        let version: String
        let title: String
        let changes: [Change]

        var id: String { version }
    }

    struct Change: Identifiable {
        let icon: String
        let text: String

        var id: String { text }
    }

    static let releases: [Release] = [
        Release(version: "0.3.0", title: "Your manga, your way", changes: [
            Change(icon: "person.2.fill", text: "With AniList connected: your picture at the top opens your profile, people to follow and a wall of what they read, manga only"),
            Change(icon: "snowflake", text: "Christmas look: falling snow, festive colours, a red accent and a Christmas icon. It turns off by itself after the holidays."),
            Change(icon: "paintpalette.fill", text: "Category icons: pick an icon and a color for each library category from Yomikaze's own icon pack."),
            Change(icon: "square.grid.2x2.fill", text: "Search shows popular, hot, latest and new series and genres from your sources"),
            Change(icon: "sparkles", text: "Sources get their own page with a featured series and top picks, and tabs and pages open with smoother animations"),
            Change(icon: "puzzlepiece.extension", text: "No built-in source anymore: Browse lists the sources you installed, with Weeb Central recommended to start"),
            Change(icon: "magnifyingglass", text: "Search looks through all your installed sources at once"),
            Change(icon: "arrow.triangle.swap", text: "Pick which source a series is read from on its page, your library place and read chapters come along"),
            Change(icon: "hand.point.up.left.fill", text: "The tour now points at the real buttons"),
            Change(icon: "puzzlepiece.extension.fill", text: "Source lists: add Yomikaze's source list or the address of another one, install the sources you like and browse them like the rest"),
            Change(icon: "map.fill", text: "A short tour shows the basics, take it again any time in Settings, About"),
            Change(icon: "rectangle.topthird.inset.filled", text: "A tidier reader: a cleaner top bar and a simpler button to bring the controls back"),
            Change(icon: "bell.badge.fill", text: "Updates: new chapters of your library in one place, checked every few hours"),
            Change(icon: "tray.and.arrow.down.fill", text: "Read your own manga: import CBZ and ZIP files"),
            Change(icon: "line.3.horizontal.decrease.circle.fill", text: "Library search, filters and saved filter groups, and a grid or list with as many columns as you like"),
            Change(icon: "crop", text: "Crop plain borders and split wide pages into two halves in paged mode"),
            Change(icon: "book.pages.fill", text: "Two pages side by side: shift the pairs by one page or show a page on its own"),
            Change(icon: "play.fill", text: "Auto scroll in vertical mode, at the speed you choose"),
            Change(icon: "square.and.arrow.down.fill", text: "Save a page to Photos or copy it"),
            Change(icon: "slider.horizontal.3", text: "More reader options: pages to load ahead, double tap zoom and hiding the controls while scrolling"),
            Change(icon: "doc.text.fill", text: "Logs you can export for bug reports"),
            Change(icon: "server.rack", text: "Your own sources: read from Komga, Kavita, Calibre-Web and other OPDS servers"),
            Change(icon: "text.viewfinder", text: "Live Text: select, copy, look up or translate the text on a page"),
            Change(icon: "chevron.down", text: "Swipe a page down to close the reader"),
            Change(icon: "clock.arrow.circlepath", text: "Double tap the History tab to continue the last series"),
        ]),
        Release(version: "0.2.7", title: "AniList and new languages", changes: [
            Change(icon: "arrow.triangle.2.circlepath", text: "AniList sync: connect your account, your manga list comes into the library, and reading progress, the library and favourites stay in sync"),
            Change(icon: "character.bubble.fill", text: "Yomikaze now speaks Hungarian, Spanish, Japanese and Chinese, and there's a pirate language too"),
            Change(icon: "star.fill", text: "Finished a series? It moves to Completed on AniList and you can rate it there"),
            Change(icon: "ipad.landscape", text: "iPad support: a sidebar, layouts that use the bigger screen, keyboard shortcuts and two pages side by side in landscape"),
            Change(icon: "gearshape.fill", text: "Settings are sorted into categories"),
            Change(icon: "hare.fill", text: "Smoother page turning, especially on iPad"),
            Change(icon: "photo.on.rectangle.angled", text: "Backgrounds: anime wallpapers by popularity, famous series and genre, the one you pick is saved on your device so it works offline too"),
            Change(icon: "list.bullet", text: "Reader: a chapter list, a progress line and the page number after each turn, and the next chapter is ready before you get there"),
            Change(icon: "iphone", text: "On iPhone Yomikaze stays upright, made for reading in portrait"),
            Change(icon: "wrench.and.screwdriver.fill", text: "Various bug fixes"),
        ]),
        Release(version: "0.2.6", title: "Stay in sync", changes: [
            Change(icon: "arrow.left.arrow.right", text: "Backups: export your library and the page you're on in every chapter, and import it on Windows or another iPhone"),
            Change(icon: "eye.slash", text: "Distraction-free reading: the controls stay hidden until you tap the small button in the corner"),
            Change(icon: "hand.tap.fill", text: "Fixed: the controls button in the reader turned the page instead of showing the controls"),
        ]),
        Release(version: "0.2.5", title: "Read your way", changes: [
            Change(icon: "hand.tap.fill", text: "Tap zones: tap the left or right edge to turn the page"),
            Change(icon: "gearshape.fill", text: "Reader options: background colour, page dimming and a gap between pages, right inside the reader"),
            Change(icon: "folder.fill", text: "Library categories: make your own and sort your series into them"),
            Change(icon: "lock.fill", text: "Lock the app with Face ID or your passcode"),
            Change(icon: "photo.on.rectangle", text: "Share a series as a picture card"),
            Change(icon: "arrow.up.left.and.arrow.down.right", text: "Covers zoom smoothly into the series page from Library, Browse and Search"),
        ]),
        Release(version: "0.2.4", title: "Make it yours", changes: [
            Change(icon: "chart.bar.fill", text: "Statistics: last read, totals, streak, the last 7 days and progress for every series"),
            Change(icon: "rectangle.3.group.fill", text: "Redesigned series page with a centred poster, fact strip, progress ring and chapter cards"),
            Change(icon: "photo.fill", text: "Banners on series pages"),
            Change(icon: "safari.fill", text: "Redesigned Browse with ranked top picks"),
            Change(icon: "paintpalette.fill", text: "Custom accent colour"),
            Change(icon: "photo.on.rectangle.angled", text: "Your own background image, with position, zoom and dimming"),
            Change(icon: "wifi.slash", text: "Offline mode switch; the app opens your downloads when there is no connection"),
            Change(icon: "magnifyingglass", text: "New search field that actually finds things"),
            Change(icon: "person.2.fill", text: "Credits page"),
            Change(icon: "sparkles", text: "Launch animation and this What's New screen"),
        ]),
        Release(version: "0.2.1", title: "New look", changes: [
            Change(icon: "app.fill", text: "New app icon"),
        ]),
        Release(version: "0.2.0", title: "Offline reading", changes: [
            Change(icon: "arrow.down.circle.fill", text: "Downloads section and download all / unread chapters"),
            Change(icon: "square.grid.3x3.fill", text: "Browse feeds: Hot, Latest, Popular and New"),
            Change(icon: "tag.fill", text: "Genre tiles with icons"),
            Change(icon: "bolt.fill", text: "Faster scrolling and page loading"),
        ]),
        Release(version: "0.1.0", title: "First build", changes: [
            Change(icon: "books.vertical.fill", text: "Library, Browse, Search, History and Settings"),
            Change(icon: "book.pages.fill", text: "Reader with vertical and paged modes"),
            Change(icon: "drop.fill", text: "Liquid Glass design"),
        ]),
    ]

    private static let seenKey = "lastSeenBuild"

    static var currentBuild: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "0"
    }

    // true on the first run after an install or update
    static var shouldPresent: Bool {
        UserDefaults.standard.string(forKey: seenKey) != currentBuild
    }

    static func markSeen() {
        UserDefaults.standard.set(currentBuild, forKey: seenKey)
    }
}

struct ChangelogView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                ForEach(Array(Changelog.releases.enumerated()), id: \.element.id) { index, release in
                    VStack(alignment: .leading, spacing: 14) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Text(release.version)
                                .font(.title2.weight(.bold).monospacedDigit())
                            Text(tr(release.title))
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                            Spacer(minLength: 0)
                            if index == 0 {
                                Text(tr("LATEST"))
                                    .font(.caption2.weight(.bold))
                                    .tracking(0.8)
                                    .foregroundStyle(.white)
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 4)
                                    .background(.tint, in: Capsule())
                            }
                        }

                        ForEach(release.changes) { change in
                            HStack(alignment: .top, spacing: 12) {
                                Image(systemName: change.icon)
                                    .font(.subheadline)
                                    .foregroundStyle(.tint)
                                    .frame(width: 24)
                                Text(tr(change.text))
                                    .font(.subheadline)
                                    .fixedSize(horizontal: false, vertical: true)
                                Spacer(minLength: 0)
                            }
                        }
                    }
                    .padding(18)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 32)
        }
        .background {
            AmbientBackground()
        }
        .navigationTitle(tr("What's New"))
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct ChangelogSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ChangelogView()
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(tr("Done")) {
                            dismiss()
                        }
                    }
                }
        }
    }
}
