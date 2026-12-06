import SwiftUI

// the people side of anilist: your profile card, a wall of what the people you follow read and
// someone's profile with a follow button. only reachable while anilist is connected, and only
// about manga: there's nothing to write here.

enum AniListSocial {
    struct Profile: Hashable, Sendable {
        var id: Int
        var name: String
        var avatar: URL?
        var banner: URL?
        var mangaCount: Int
        var chaptersRead: Int
        var isFollowing: Bool
        var isFollower: Bool
    }

    struct Person: Hashable, Identifiable, Sendable {
        var id: Int
        var name: String
        var avatar: URL?
    }

    struct Media: Hashable, Sendable {
        var id: Int
        var title: String
        var cover: URL?
    }

    struct Activity: Hashable, Identifiable, Sendable {
        var id: Int
        var user: Person
        var status: String
        var progress: String
        var createdAt: Date
        var media: Media
    }

    struct Reading: Hashable, Identifiable, Sendable {
        var media: Media
        var status: String
        var progress: Int

        var id: Int { media.id }
    }

    private static let profileFields = "id name avatar { large } bannerImage isFollowing isFollower statistics { manga { count chaptersRead } }"
    private static let mediaFields = "id title { userPreferred } coverImage { large }"

    private static func url(_ value: Any?) -> URL? {
        guard let text = value as? String, !text.isEmpty else { return nil }
        return URL(string: text)
    }

    private static func profile(_ value: [String: Any]) -> Profile {
        let manga = ((value["statistics"] as? [String: Any])?["manga"] as? [String: Any]) ?? [:]
        return Profile(
            id: value["id"] as? Int ?? 0,
            name: value["name"] as? String ?? "",
            avatar: url((value["avatar"] as? [String: Any])?["large"]),
            banner: url(value["bannerImage"]),
            mangaCount: manga["count"] as? Int ?? 0,
            chaptersRead: manga["chaptersRead"] as? Int ?? 0,
            isFollowing: value["isFollowing"] as? Bool ?? false,
            isFollower: value["isFollower"] as? Bool ?? false
        )
    }

    private static func person(_ value: [String: Any]) -> Person {
        let avatar = value["avatar"] as? [String: Any]
        return Person(id: value["id"] as? Int ?? 0, name: value["name"] as? String ?? "", avatar: url(avatar?["medium"]) ?? url(avatar?["large"]))
    }

    private static func media(_ value: [String: Any]) -> Media {
        Media(
            id: value["id"] as? Int ?? 0,
            title: (value["title"] as? [String: Any])?["userPreferred"] as? String ?? "",
            cover: url((value["coverImage"] as? [String: Any])?["large"])
        )
    }

    // your own profile, or someone else's with their id
    @MainActor
    static func profile(userID: Int?) async throws -> Profile {
        let data: [String: Any]?
        if let userID {
            data = try await AniListSync.shared.socialRequest("query ($id: Int) { User(id: $id) { \(profileFields) } }", ["id": userID])["User"] as? [String: Any]
        } else {
            data = try await AniListSync.shared.socialRequest("query { Viewer { \(profileFields) } }", [:])["Viewer"] as? [String: Any]
        }
        guard let data else { throw URLError(.badServerResponse) }
        return profile(data)
    }

    // what the people you follow read lately, newest first
    @MainActor
    static func feed(page: Int) async throws -> (items: [Activity], hasMore: Bool) {
        let query = "query ($page: Int) { Page(page: $page, perPage: 25) { pageInfo { hasNextPage } activities(isFollowing: true, type: MANGA_LIST, sort: ID_DESC) { ... on ListActivity { id status progress createdAt user { id name avatar { medium } } media { \(mediaFields) } } } } }"
        let data = try await AniListSync.shared.socialRequest(query, ["page": page])
        let pageData = data["Page"] as? [String: Any] ?? [:]
        let list = pageData["activities"] as? [[String: Any]] ?? []
        let items = list.compactMap { value -> Activity? in
            guard let mediaValue = value["media"] as? [String: Any], let userValue = value["user"] as? [String: Any] else { return nil }
            return Activity(
                id: value["id"] as? Int ?? 0,
                user: person(userValue),
                status: value["status"] as? String ?? "",
                progress: value["progress"] as? String ?? "",
                createdAt: Date(timeIntervalSince1970: TimeInterval(value["createdAt"] as? Int ?? 0)),
                media: media(mediaValue)
            )
        }
        let hasMore = (pageData["pageInfo"] as? [String: Any])?["hasNextPage"] as? Bool ?? false
        return (items, hasMore)
    }

    // the people someone follows
    @MainActor
    static func following(userID: Int) async throws -> [Person] {
        let query = "query ($id: Int!) { Page(perPage: 50) { following(userId: $id, sort: USERNAME) { id name avatar { medium } } } }"
        let data = try await AniListSync.shared.socialRequest(query, ["id": userID])
        let list = (data["Page"] as? [String: Any])?["following"] as? [[String: Any]] ?? []
        return list.map(person)
    }

    // someone's manga, the ones touched last first
    @MainActor
    static func reading(userID: Int) async throws -> [Reading] {
        let query = "query ($id: Int) { Page(perPage: 30) { mediaList(userId: $id, type: MANGA, sort: UPDATED_TIME_DESC) { status progress media { \(mediaFields) } } } }"
        let data = try await AniListSync.shared.socialRequest(query, ["id": userID])
        let list = (data["Page"] as? [String: Any])?["mediaList"] as? [[String: Any]] ?? []
        return list.compactMap { value in
            guard let mediaValue = value["media"] as? [String: Any] else { return nil }
            return Reading(media: media(mediaValue), status: value["status"] as? String ?? "", progress: value["progress"] as? Int ?? 0)
        }
    }

    // follows or unfollows, returns whether you follow them afterwards
    @MainActor
    static func toggleFollow(userID: Int) async throws -> Bool {
        let data = try await AniListSync.shared.socialRequest("mutation ($id: Int) { ToggleFollow(userId: $id) { isFollowing } }", ["id": userID])
        return (data["ToggleFollow"] as? [String: Any])?["isFollowing"] as? Bool ?? false
    }

    // "read chapter" and the like come in english from anilist
    static func action(status: String, progress: String) -> String {
        let progress = progress.trimmingCharacters(in: .whitespaces)
        switch status.trimmingCharacters(in: .whitespaces) {
        case "read chapter" where !progress.isEmpty: return tr("read chapter {n}", ["n": progress])
        case "reread chapter" where !progress.isEmpty: return tr("reread chapter {n}", ["n": progress])
        case "completed": return tr("finished")
        case "plans to read": return tr("plans to read")
        case "dropped": return tr("dropped")
        case "paused reading": return tr("paused")
        case let other: return progress.isEmpty ? other : "\(other) \(progress)"
        }
    }

    static func statusLabel(_ status: String) -> String {
        switch status {
        case "CURRENT": return tr("Reading")
        case "PLANNING": return tr("Plan to read")
        case "COMPLETED": return tr("Completed")
        case "DROPPED": return tr("Dropped")
        case "PAUSED": return tr("Paused")
        case "REPEATING": return tr("Rereading")
        default: return ""
        }
    }
}

// your own profile, loaded once in a while and shared by settings and the friends page
@MainActor
@Observable
final class MyAniListProfile {
    static let shared = MyAniListProfile()

    var profile: AniListSocial.Profile?
    private var loadedAt: Date?
    // several screens ask at once, only one request goes out
    private var loading = false

    func refresh(force: Bool = false) async {
        guard AniListSync.shared.isConnected else {
            profile = nil
            return
        }
        if !force, let loadedAt, Date().timeIntervalSince(loadedAt) < 600, profile != nil { return }
        guard !loading else { return }
        loading = true
        defer { loading = false }
        if let fresh = try? await AniListSocial.profile(userID: nil) {
            profile = fresh
            loadedAt = Date()
        }
    }
}

private struct Avatar: View {
    let url: URL?
    var size: CGFloat

    var body: some View {
        Group {
            if let url {
                RemoteImage(url: url, maxWidth: 200)
            } else {
                Image(systemName: "person.fill")
                    .font(.system(size: size * 0.45))
                    .foregroundStyle(.tint)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.accentColor.opacity(0.2))
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
    }
}

// your small anilist picture at the top of the main screens, opens your profile and friends.
// nothing shows without anilist connected.
struct ProfileButton: View {
    @Environment(AppRouter.self) private var router
    private let me = MyAniListProfile.shared
    private let sync = AniListSync.shared

    var body: some View {
        if sync.isConnected {
            Button {
                router.showProfile = true
            } label: {
                Avatar(url: me.profile?.avatar, size: 30)
                    .overlay(Circle().stroke(Color.accentColor.opacity(0.7), lineWidth: 1.5))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(tr("Your profile"))
            .task(id: sync.user?.id) {
                await me.refresh()
            }
        }
    }
}

// the picture on its own at the right end of the top bar, without a glass bubble around it
struct ProfileToolbarItem: ToolbarContent {
    var body: some ToolbarContent {
        if AniListSync.shared.isConnected {
            ToolbarSpacer(.fixed, placement: .topBarTrailing)
            ToolbarItem(placement: .topBarTrailing) {
                ProfileButton()
            }
            .sharedBackgroundVisibility(.hidden)
        }
    }
}

// the profile sheet the picture opens
struct ProfileSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            FriendsView()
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

// banner, picture, name and a few numbers
struct ProfileCard: View {
    let profile: AniListSocial.Profile

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Group {
                if let banner = profile.banner {
                    RemoteImage(url: banner, maxWidth: 1000)
                } else {
                    LinearGradient(colors: [Color.accentColor.opacity(0.9), Color.accentColor.opacity(0.5)], startPoint: .topLeading, endPoint: .bottomTrailing)
                }
            }
            .frame(height: 96)
            .frame(maxWidth: .infinity)
            .clipped()

            HStack(alignment: .bottom, spacing: 12) {
                Avatar(url: profile.avatar, size: 72)
                    .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 3))
                    .offset(y: -28)
                    .padding(.bottom, -28)
                VStack(alignment: .leading, spacing: 2) {
                    Text(profile.name)
                        .font(.title3.weight(.bold))
                        .lineLimit(1)
                    Text(tr("{count} manga · {chapters} chapters read", ["count": profile.mangaCount, "chapters": profile.chaptersRead]))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14)
            .padding(.top, 8)
            .padding(.bottom, 12)
        }
        .background(.quaternary.opacity(0.5))
        .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
    }
}

struct FriendsView: View {
    @Environment(AppRouter.self) private var router
    @State private var items: [AniListSocial.Activity] = []
    @State private var page = 1
    @State private var hasMore = false
    @State private var loading = false
    @State private var error: String?
    @State private var following: [AniListSocial.Person]?

    private let me = MyAniListProfile.shared

    var body: some View {
        List {
            if let profile = me.profile {
                Section {
                    ZoomLink {
                        AniListUserView(userID: profile.id)
                    } label: {
                        ProfileCard(profile: profile)
                    }
                    .listRowInsets(EdgeInsets(top: 6, leading: 6, bottom: 6, trailing: 6))
                }
            }

            Section(tr("People you follow")) {
                if let following {
                    if following.isEmpty {
                        Text(tr("You don't follow anyone yet. Open someone's profile to follow them."))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        ScrollView(.horizontal) {
                            HStack(spacing: 14) {
                                ForEach(following) { person in
                                    ZoomLink {
                                        AniListUserView(userID: person.id)
                                    } label: {
                                        VStack(spacing: 6) {
                                            Avatar(url: person.avatar, size: 54)
                                            Text(person.name)
                                                .font(.caption)
                                                .lineLimit(1)
                                                .frame(width: 70)
                                        }
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                            .padding(.vertical, 4)
                        }
                        .scrollIndicators(.hidden)
                    }
                } else {
                    ProgressView()
                }
            }

            Section(tr("What they read")) {
                if let error, items.isEmpty {
                    Text(error)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                } else if items.isEmpty && loading {
                    ProgressView()
                } else if items.isEmpty {
                    Text(tr("Nothing yet. When the people you follow read manga, it shows up here."))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                ForEach(items) { activity in
                    row(activity)
                }
                if hasMore {
                    Button {
                        Task { await load(page: page + 1) }
                    } label: {
                        if loading {
                            ProgressView()
                        } else {
                            Text(tr("Show more"))
                        }
                    }
                    .disabled(loading)
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background {
            AmbientBackground()
        }
        .navigationTitle(me.profile?.name ?? tr("Friends"))
        .task {
            await me.refresh()
            if items.isEmpty {
                await load(page: 1)
            }
            if following == nil, let id = me.profile?.id {
                following = (try? await AniListSocial.following(userID: id)) ?? []
            }
        }
        .refreshable {
            await me.refresh(force: true)
            await load(page: 1)
            if let id = me.profile?.id {
                following = (try? await AniListSocial.following(userID: id)) ?? []
            }
        }
    }

    private func row(_ activity: AniListSocial.Activity) -> some View {
        HStack(spacing: 12) {
            ZoomLink {
                AniListUserView(userID: activity.user.id)
            } label: {
                Avatar(url: activity.user.avatar, size: 40)
            }
            .buttonStyle(.plain)
            Button {
                router.search(activity.media.title)
            } label: {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("\(activity.user.name) \(AniListSocial.action(status: activity.status, progress: activity.progress))")
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(1)
                        Text(activity.media.title)
                            .font(.subheadline)
                            .foregroundStyle(.tint)
                            .lineLimit(1)
                        Text(activity.createdAt.formatted(.relative(presentation: .named)))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 6)
                    RemoteImage(url: activity.media.cover, maxWidth: 160)
                        .frame(width: 44, height: 64)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint(tr("Find it in your sources"))
        }
    }

    private func load(page wanted: Int) async {
        loading = true
        defer { loading = false }
        do {
            let result = try await AniListSocial.feed(page: wanted)
            if wanted <= 1 {
                items = result.items
            } else {
                let known = Set(items.map(\.id))
                items += result.items.filter { !known.contains($0.id) }
            }
            hasMore = result.hasMore
            page = wanted
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct AniListUserView: View {
    let userID: Int

    @Environment(AppRouter.self) private var router
    @State private var profile: AniListSocial.Profile?
    @State private var reading: [AniListSocial.Reading] = []
    @State private var error: String?
    @State private var following = false
    @State private var working = false
    @State private var followError: String?

    private var isMe: Bool { MyAniListProfile.shared.profile?.id == userID }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                if let profile {
                    ProfileCard(profile: profile)
                    HStack(spacing: 12) {
                        if !isMe {
                            if working {
                                ProgressView()
                            } else if following {
                                Button {
                                    Task { await toggleFollow() }
                                } label: {
                                    Label(tr("Following"), systemImage: "checkmark")
                                }
                                .buttonStyle(.glass)
                            } else {
                                Button {
                                    Task { await toggleFollow() }
                                } label: {
                                    Label(tr("Follow"), systemImage: "person.badge.plus")
                                }
                                .buttonStyle(.glassProminent)
                            }
                            if profile.isFollower {
                                Text(tr("Follows you"))
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        Spacer()
                        if let page = URL(string: "https://anilist.co/user/\(profile.name)") {
                            Link(tr("Open on AniList"), destination: page)
                                .font(.footnote.weight(.semibold))
                        }
                    }
                    if let followError {
                        Text(followError)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }

                    Text(tr("Reading lately"))
                        .font(.title3.weight(.bold))
                    if reading.isEmpty {
                        Text(tr("No manga on this list yet."))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    } else {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 14)], alignment: .leading, spacing: 18) {
                            ForEach(reading) { entry in
                                Button {
                                    router.search(entry.media.title)
                                } label: {
                                    VStack(alignment: .leading, spacing: 4) {
                                        RemoteImage(url: entry.media.cover, maxWidth: 300)
                                            .aspectRatio(1 / 1.45, contentMode: .fit)
                                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                                        Text(entry.media.title)
                                            .font(.caption.weight(.semibold))
                                            .lineLimit(2)
                                        Text(entry.progress > 0 ? tr("Chapter {n}", ["n": entry.progress]) : AniListSocial.statusLabel(entry.status))
                                            .font(.caption2)
                                            .foregroundStyle(.secondary)
                                    }
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                } else if let error {
                    ContentUnavailableView {
                        Label(tr("Couldn't load this profile."), systemImage: "person.crop.circle.badge.exclamationmark")
                    } description: {
                        Text(error)
                    } actions: {
                        Button(tr("Try again")) {
                            Task { await load() }
                        }
                    }
                } else {
                    ProgressView()
                        .frame(maxWidth: .infinity)
                        .padding(.top, 60)
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 24)
        }
        .background {
            AmbientBackground()
        }
        .navigationTitle(profile?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            if profile == nil {
                await load()
            }
        }
    }

    private func load() async {
        error = nil
        do {
            let loaded = try await AniListSocial.profile(userID: userID)
            profile = loaded
            following = loaded.isFollowing
            reading = (try? await AniListSocial.reading(userID: userID)) ?? []
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func toggleFollow() async {
        working = true
        followError = nil
        defer { working = false }
        do {
            following = try await AniListSocial.toggleFollow(userID: userID)
        } catch {
            followError = error.localizedDescription
        }
    }
}
