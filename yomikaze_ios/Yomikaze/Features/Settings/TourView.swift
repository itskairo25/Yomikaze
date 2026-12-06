import SwiftUI
import UIKit

// the short tour of the basics, shown once on the first launch and again from Settings, About.
// it dims the app and puts a spotlight on the real buttons, with a bubble explaining each one.
enum Tour {
    static let seenKey = "tourSeen"

    static var shouldPresent: Bool {
        !UserDefaults.standard.bool(forKey: seenKey)
    }

    static func markSeen() {
        UserDefaults.standard.set(true, forKey: seenKey)
    }

    enum Target {
        // a tab of the tab bar
        case tab(AppTab, String)
        // a button inside the app, see tourAnchor()
        case anchor(String)
    }

    struct Step: Identifiable {
        let icon: String
        let color: Color
        let title: String
        let text: String
        // the page shown behind the step
        let tab: AppTab
        // what the spotlight is on, none puts the bubble in the middle
        let target: Target?
        // smaller hints under the text
        let tips: [(icon: String, text: String)]

        var id: String { title }
    }

    static let steps: [Step] = [
        Step(icon: "books.vertical.fill", color: .purple, title: "Welcome to Yomikaze",
             text: "A manga reader that keeps your library, your progress and your downloads on your iPhone. Here's a quick look around.",
             tab: .library, target: nil, tips: []),
        Step(icon: "safari.fill", color: .orange, title: "Browse",
             text: "Browse lists the sources you installed. Yomikaze doesn't come with any, so this is where you start.",
             tab: .browse, target: .tab(.browse, "Browse"), tips: []),
        Step(icon: "puzzlepiece.extension.fill", color: .orange, title: "Add sources",
             text: "Install sources from here. Weeb Central is a good first one, many more are in Yomikaze's source list.",
             tab: .browse, target: .anchor("sources-button"), tips: []),
        Step(icon: "magnifyingglass", color: .cyan, title: "Search",
             text: "Search looks for a title in all your sources at once.",
             tab: .search, target: .tab(.search, "Search"), tips: []),
        Step(icon: "bookmark.fill", color: .pink, title: "Your library",
             text: "Open a series and save it to your Library. You can import your own CBZ and ZIP files here too.",
             tab: .library, target: .tab(.library, "Library"), tips: []),
        Step(icon: "bell.fill", color: .yellow, title: "Updates",
             text: "New chapters of the series you saved show up under the bell.",
             tab: .library, target: .anchor("updates-button"), tips: []),
        Step(icon: "book.fill", color: .blue, title: "Reading",
             text: "Tap the middle of a page to show the controls, the left or right edge to turn the page.",
             tab: .library, target: nil, tips: [
                 ("text.alignleft", "Tap the title at the top for the chapter list"),
                 ("chevron.down", "Swipe a page down to close the reader"),
                 ("puzzlepiece.extension", "With more sources, pick where a series is read from on its page"),
             ]),
        Step(icon: "clock.fill", color: .green, title: "Pick up where you left off",
             text: "History remembers the page you're on in every chapter. Double tap the History tab to jump straight back in.",
             tab: .history, target: .tab(.history, "History"), tips: []),
        Step(icon: "gearshape.fill", color: .indigo, title: "Make it yours",
             text: "Accent colour, background, language, backups and AniList are in Settings. You can see this tour again in Settings, About.",
             tab: .settings, target: .tab(.settings, "Settings"), tips: []),
    ]

    static let tabOrder: [AppTab] = [.library, .browse, .search, .history, .settings]
}

// where the buttons the tour points at are on screen
@MainActor
enum TourAnchors {
    private struct Entry {
        var frame: CGRect = .zero
        var shownAt = Date()
    }

    // the same button can be on more than one page (the empty browse and search pages),
    // only the ones on screen count and the latest one wins
    private static var entries: [String: [UUID: Entry]] = [:]

    static func update(_ key: String, _ token: UUID, _ frame: CGRect) {
        entries[key, default: [:]][token, default: Entry()].frame = frame
    }

    static func appeared(_ key: String, _ token: UUID) {
        entries[key, default: [:]][token, default: Entry()].shownAt = Date()
    }

    static func gone(_ key: String, _ token: UUID) {
        entries[key]?[token] = nil
    }

    static func frame(for target: Tour.Target) -> CGRect? {
        switch target {
        case .anchor(let key):
            let screen = keyWindow?.bounds ?? .infinite
            guard let entry = entries[key]?.values
                .filter({ $0.frame.width > 1 && $0.frame.height > 1 && screen.intersects($0.frame) })
                .max(by: { $0.shownAt < $1.shownAt })
            else { return nil }
            // toolbar buttons measure only their icon, the glass button around it is bigger
            let frame = entry.frame
            let grow = CGSize(width: max(0, 44 - frame.width) / 2, height: max(0, 44 - frame.height) / 2)
            return frame.insetBy(dx: -grow.width, dy: -grow.height)
        case .tab(let tab, let title):
            return tabFrame(tab, title: tr(title))
        }
    }

    private static var keyWindow: UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first(where: \.isKeyWindow)
    }

    // the tab bar is drawn by the system, so its buttons are looked up in the window
    private static func tabFrame(_ tab: AppTab, title: String) -> CGRect? {
        guard let window = keyWindow,
            let bar = first(UITabBar.self, in: window),
            !bar.isHidden, bar.alpha > 0.01
        else { return nil }
        let index = Tour.tabOrder.firstIndex(of: tab) ?? 0

        // the buttons themselves when the system lets us find them
        var buttons: [UIView] = []
        collect(in: bar, where: { view in
            let name = String(describing: type(of: view))
            return name.contains("TabBarButton") || name.contains("TabButton")
        }, into: &buttons)
        buttons = buttons.filter { $0.bounds.width > 20 && !$0.isHidden }
        if let match = buttons.first(where: { $0.accessibilityLabel == title }) {
            return match.convert(match.bounds, to: window).insetBy(dx: -2, dy: -2)
        }
        if buttons.count == Tour.tabOrder.count {
            let sorted = buttons.sorted { $0.convert($0.bounds, to: window).minX < $1.convert($1.bounds, to: window).minX }
            let button = sorted[index]
            return button.convert(button.bounds, to: window).insetBy(dx: -2, dy: -2)
        }

        // otherwise an even share of the bar's bottom row: the bar can also hold the continue reading
        // accessory above the tabs and reaches into the home indicator area
        let frame = bar.convert(bar.bounds, to: window)
        let bottom = window.safeAreaInsets.bottom
        let rowBottom = min(frame.maxY, window.bounds.maxY - max(bottom - 12, 0))
        let rowHeight = min(frame.height, 58)
        let inset = frame.width * 0.06
        let width = (frame.width - inset * 2) / CGFloat(Tour.tabOrder.count)
        return CGRect(x: frame.minX + inset + width * CGFloat(index), y: rowBottom - rowHeight, width: width, height: rowHeight)
    }

    private static func first<T: UIView>(_ type: T.Type, in view: UIView) -> T? {
        if let found = view as? T { return found }
        for child in view.subviews {
            if let found = first(type, in: child) { return found }
        }
        return nil
    }

    private static func collect(in view: UIView, where matches: (UIView) -> Bool, into found: inout [UIView]) {
        for child in view.subviews {
            if matches(child) {
                found.append(child)
            } else {
                collect(in: child, where: matches, into: &found)
            }
        }
    }
}

private struct TourAnchorModifier: ViewModifier {
    let key: String
    @State private var token = UUID()

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { proxy in
                proxy.frame(in: .global)
            } action: { frame in
                TourAnchors.update(key, token, frame)
            }
            .onAppear {
                TourAnchors.appeared(key, token)
            }
            .onDisappear {
                TourAnchors.gone(key, token)
            }
    }
}

extension View {
    // lets the tour put its spotlight on this view
    func tourAnchor(_ key: String) -> some View {
        modifier(TourAnchorModifier(key: key))
    }
}

// a dark cover with a rounded hole, the hole glides from one button to the next
private struct SpotlightShape: Shape {
    var hole: CGRect

    var animatableData: AnimatablePair<AnimatablePair<CGFloat, CGFloat>, AnimatablePair<CGFloat, CGFloat>> {
        get { AnimatablePair(AnimatablePair(hole.minX, hole.minY), AnimatablePair(hole.width, hole.height)) }
        set { hole = CGRect(x: newValue.first.first, y: newValue.first.second, width: newValue.second.first, height: newValue.second.second) }
    }

    func path(in rect: CGRect) -> Path {
        var path = Path(rect)
        if hole.width > 1 && hole.height > 1 {
            let radius = min(hole.width, hole.height) / 2
            path.addRoundedRect(in: hole, cornerSize: CGSize(width: min(radius, 18), height: min(radius, 18)), style: .continuous)
        }
        return path
    }
}

struct TourOverlay: View {
    let router: AppRouter
    let onFinish: () -> Void

    @State private var index = 0
    @State private var hole: CGRect = .zero
    @State private var pulse = false

    private var step: Tour.Step { Tour.steps[index] }
    private var isLast: Bool { index == Tour.steps.count - 1 }

    var body: some View {
        GeometryReader { proxy in
            let size = proxy.size
            let spotlight = hole.width > 1 ? hole : CGRect(x: size.width / 2, y: size.height / 2, width: 0, height: 0)
            ZStack(alignment: .topLeading) {
                SpotlightShape(hole: spotlight)
                    .fill(Color.black.opacity(0.62), style: FillStyle(eoFill: true))
                    .contentShape(Rectangle())
                    .onTapGesture {}

                if hole.width > 1 {
                    let radius = min(min(hole.width, hole.height) / 2, 18)
                    RoundedRectangle(cornerRadius: radius, style: .continuous)
                        .stroke(.tint, lineWidth: 2.5)
                        .frame(width: hole.width, height: hole.height)
                        .position(x: hole.midX, y: hole.midY)
                        .allowsHitTesting(false)
                    RoundedRectangle(cornerRadius: radius + 6, style: .continuous)
                        .stroke(.tint.opacity(pulse ? 0 : 0.5), lineWidth: 2)
                        .frame(width: hole.width + (pulse ? 18 : 6), height: hole.height + (pulse ? 18 : 6))
                        .position(x: hole.midX, y: hole.midY)
                        .allowsHitTesting(false)
                }

                bubbleLayout(size: size)
            }
        }
        .ignoresSafeArea()
        .task(id: index) {
            await moveSpotlight()
        }
        .onAppear {
            withAnimation(.easeOut(duration: 1.3).repeatForever(autoreverses: false)) {
                pulse = true
            }
        }
    }

    // above the spotlight when it's low on the screen, below it otherwise, in the middle without one
    @ViewBuilder
    private func bubbleLayout(size: CGSize) -> some View {
        VStack(spacing: 0) {
            if hole.width <= 1 {
                Spacer(minLength: 0)
                bubble
                Spacer(minLength: 0)
            } else if hole.midY > size.height / 2 {
                Spacer(minLength: 0)
                bubble
                Spacer().frame(height: max(size.height - hole.minY + 18, 0))
            } else {
                Spacer().frame(height: hole.maxY + 18)
                bubble
                Spacer(minLength: 0)
            }
        }
        .frame(width: size.width, height: size.height)
        .animation(.spring(duration: 0.45), value: hole)
    }

    private var bubble: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: step.icon)
                    .font(.system(size: 19, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 42, height: 42)
                    .background(step.color.gradient, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(tr("{n} of {total}", ["n": index + 1, "total": Tour.steps.count]))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text(tr(step.title))
                        .font(.title3.weight(.bold))
                }
                Spacer(minLength: 8)
                if !isLast {
                    Button(tr("Skip")) {
                        finish()
                    }
                    .font(.subheadline.weight(.semibold))
                }
            }
            Text(tr(step.text))
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(step.tips, id: \.text) { tip in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Image(systemName: tip.icon)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.tint)
                        .frame(width: 22)
                    Text(tr(tip.text))
                        .font(.footnote)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            HStack(spacing: 10) {
                HStack(spacing: 5) {
                    ForEach(Tour.steps.indices, id: \.self) { dot in
                        Capsule()
                            .fill(dot == index ? AnyShapeStyle(.tint) : AnyShapeStyle(.quaternary))
                            .frame(width: dot == index ? 16 : 6, height: 6)
                    }
                }
                Spacer(minLength: 4)
                if index > 0 {
                    Button {
                        index -= 1
                    } label: {
                        Image(systemName: "chevron.left")
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(.glass)
                    .accessibilityLabel(tr("Back"))
                }
                Button {
                    if isLast {
                        finish()
                    } else {
                        index += 1
                    }
                } label: {
                    Text(isLast ? tr("Start reading") : tr("Next"))
                        .font(.subheadline.weight(.semibold))
                        .padding(.horizontal, 6)
                }
                .buttonStyle(.glassProminent)
            }
        }
        .padding(18)
        .frame(maxWidth: 420)
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .padding(.horizontal, 16)
        .animation(.snappy, value: index)
    }

    // shows the step's page, waits for it to settle and moves the spotlight there
    private func moveSpotlight() async {
        if router.selectedTab != step.tab {
            router.selectedTab = step.tab
        }
        // measured twice: the page still moves a little right after the tab changes
        for wait in [380, 420] {
            try? await Task.sleep(for: .milliseconds(wait))
            guard !Task.isCancelled else { return }
            let frame = step.target.flatMap { TourAnchors.frame(for: $0) }.map { $0.insetBy(dx: -6, dy: -6) } ?? .zero
            if frame != hole {
                withAnimation(.spring(duration: 0.45)) {
                    hole = frame
                }
            }
        }
    }

    private func finish() {
        Tour.markSeen()
        router.selectedTab = .library
        withAnimation(.easeOut(duration: 0.25)) {
            onFinish()
        }
    }
}
