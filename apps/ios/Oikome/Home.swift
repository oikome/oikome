// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

import SwiftUI

/// Home: the photo the owner put there, then what is worth knowing now, then the rest of the cards the owner arranged
/// on the computer, read-only and in their order. Cards of one kind share one row to swipe through.
struct HomeView: View {
    @Environment(Store.self) private var store
    @Environment(\.zoom) private var zoom
    @State private var photo: (space: String, file: FileItem)?
    @State private var updates: [Update] = []
    @State private var phoneCards: Set<String> = []

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 40) {
                VStack(alignment: .leading, spacing: 16) {
                    if let photo, has("photo") { cover(photo) }
                    if !facts.isEmpty { notices }
                }
                if store.syncedAt != nil && store.collections.isEmpty {
                    Text(t("ios.noCollections", store.homeName)).font(.oSub).foregroundStyle(Ink.ink2).padding(.horizontal, 20)
                }
                ForEach(rows, id: \.self) { row($0) }
            }
            .padding(.top, 8).padding(.bottom, 32)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Ink.paper)
        .navigationTitle(t("nav.home")).navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) { computer }
            // The computer's name stands for the title.
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1).accessibilityHidden(true) }
            ToolbarItem(placement: .topBarTrailing) {
                Button { store.showSettings = true } label: { Image(systemName: "gearshape").foregroundStyle(Ink.ink) }
                    .accessibilityLabel(t("nav.settings")).accessibilityIdentifier("settings")
            }
        }
        .refreshable { await store.refresh(); await load() }
        .task(id: store.syncedAt) { await load() }
    }

    /// Which computer this is and whether it can be reached; the rest on tap.
    private var computer: some View {
        Button { store.showComputer = true } label: {
            HStack(spacing: 8) {
                // The dot sits in a notch cut out of the sign.
                Glyph("computer", size: 22)
                    .overlay(alignment: .bottomTrailing) { Circle().frame(width: 13, height: 13).offset(x: 5, y: 2).blendMode(.destinationOut) }
                    .compositingGroup()
                    .overlay(alignment: .bottomTrailing) { ConnectionDot(connected: store.status.connected, size: 9).offset(x: 3) }
                Text(store.homeName).font(.oTitle).lineLimit(1).frame(maxWidth: 200).fixedSize(horizontal: true, vertical: false)
                Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold)).foregroundStyle(Ink.ink2)
            }
            .foregroundStyle(Ink.ink)
        }
        .accessibilityLabel("\(store.homeName), \(store.stateWords)")
        .accessibilityIdentifier("status")
    }

    /// The owner's cards, or the first set a data center starts with.
    private var cards: [HomeCard] {
        let arranged = store.info?.homeCards ?? ["recent", "photo", "activity", "places"].map { HomeCard(id: $0) }
        return arranged.filter { !$0.id.hasPrefix("plugin:") || phoneCards.contains($0.id) }
    }

    private func has(_ id: String) -> Bool { cards.contains { $0.id == id } }

    private enum Row { case pins, recent, charts, web }

    private func kind(_ card: HomeCard) -> Row? {
        if card.pin != nil { return .pins }
        if card.id == "recent" { return .recent }
        if let chart = card.chart { return ChartShape(chart)?.isTile == true ? .charts : .web }
        return ["totals:", "latest:", "plugin:"].contains(where: card.id.hasPrefix) ? .web : nil
    }

    /// The rows, each where its first card is.
    private var rows: [Row] {
        cards.compactMap(kind).reduce(into: []) { if !$0.contains($1) { $0.append($1) } }
    }

    private func row(_ row: Row) -> some View {
        let shown = cards.filter { kind($0) == row }
        return VStack(alignment: .leading, spacing: 16) {
            switch row {
            case .pins:
                SectionHeader(title: t("ios.pinned"))
                Shelf(items: shown, width: 160) { pinned($0, alone: shown.count == 1) }
            case .recent:
                if !updates.isEmpty {
                    SectionHeader(title: t("ios.recentlyUpdated")) {
                        Button { store.showCollections() } label: { MoreLabel(t("home.allCollections")) }.buttonStyle(CardPress())
                    }
                    Shelf(items: updates, width: 240, card: updated)
                }
            case .charts:
                SectionHeader(title: t("home.charts"))
                Shelf(items: shown, width: 160, card: chart)
            case .web:
                if !rows.contains(.charts), shown.contains(where: { $0.chart != nil }) { SectionHeader(title: t("home.charts")) }
                Shelf(items: shown, width: 272, card: web)
            }
        }
    }

    private func load() async {
        async let plugins = try? Core.call("list_plugins", as: [Plugin].self)
        let store = store, mine = store.mine
        async let changed = Update.read(mine)
        let newest: [(space: String, file: FileItem)] = await withTaskGroup(of: (space: String, file: FileItem)?.self) { group in
            for space in mine {
                group.addTask {
                    await store.preview(of: space).recent.filter { $0.kind == "image" && $0.hasThumb }
                        .max { $0.when < $1.when }.map { (space: space.name, file: $0) }
                }
            }
            return await group.reduce(into: []) { if let found = $1 { $0.append(found) } }
        }
        // Of two copies of one picture, the one with a title.
        photo = newest.max { ($0.file.when, $0.file.givenTitle == nil ? 0 : 1) < ($1.file.when, $1.file.givenTitle == nil ? 0 : 1) }
        updates = await changed
        phoneCards = Set((await plugins ?? []).filter { $0.installed && $0.platforms["ios"] != nil }.flatMap(\.cardIds))
    }

    private func cover(_ photo: (space: String, file: FileItem)) -> some View {
        let file = photo.file
        let facts = [file.place ?? "", file.taken.map(Dates.readable) ?? ""].filter { !$0.isEmpty }
        return NavigationLink(value: Route.photo(photo.space, file.path)) {
            PhotoCover(space: photo.space, picture: file, title: file.givenTitle ?? store.title(of: photo.space), lines: facts)
        }
        .buttonStyle(CardPress())
        .modifier(ZoomSource(id: photo.space + "/" + file.path, zoom: zoom))
        .padding(.horizontal, 20)
        .accessibilityIdentifier("cover")
    }

    // MARK: Worth knowing now

    private enum Fact {
        case offline
        case stopped([Source])
        case full(Storage)
        case opened([AccessItem])
    }

    /// Only what is true now, the most pressing first.
    private var facts: [Fact] {
        var facts: [Fact] = store.status.connected ? [] : [.offline]
        let stopped = store.sources.filter(\.stopped)
        if !stopped.isEmpty { facts.append(.stopped(stopped)) }
        facts += store.storages.filter(\.nearlyFull).map(Fact.full)
        var seen = Set<String>()
        let others = store.others.filter { Calendar.current.isDateInToday($0.at) && seen.insert($0.did ?? $0.name ?? "").inserted }
        if has("activity"), !others.isEmpty { facts.append(.opened(others)) }
        return facts
    }

    private var notices: some View {
        VStack(spacing: 0) {
            ForEach(Array(facts.enumerated()), id: \.offset) { index, fact in
                if index > 0 { Hairline(color: Ink.line2) }
                notice(fact)
            }
        }
        .buttonStyle(CardPress())
        .padding(.horizontal, 20)
    }

    @ViewBuilder private func notice(_ fact: Fact) -> some View {
        switch fact {
        case .offline: OfflineNotice()
        case .stopped(let sources) where sources.count == 1:
            Button { store.show(sources[0].space, folder: nil) } label: { SourceNotice(source: sources[0], opens: true) }
        case .stopped(let sources):
            Notice(warning: t("ios.sourcesStopped", sources.count), note: t("ios.fixOnComputer", store.homeName))
        case .full(let storage):
            Button { store.showComputer = true } label: {
                Notice(warning: t("status.storageAlmostFull", store.title(of: storage)),
                       note: t("status.storageDetail", bytes(storage.freeBytes ?? 0), bytes(storage.totalBytes ?? 0)), opens: true)
            }
        case .opened(let others):
            NavigationLink(value: Route.activity) {
                Notice(title: Activity.whoLine(others.map { Activity.who($0) }), opens: true) { Avatar(item: others[0]) }
            }
            .accessibilityIdentifier("activity")
        }
    }

    // MARK: Cards

    @ViewBuilder private func pinned(_ card: HomeCard, alone: Bool) -> some View {
        if let pin = card.pin {
            NavigationLink(value: pin.route) {
                if pin.path == nil, let collection = store.collection(pin.space) {
                    CollectionCard(space: collection, ratio: alone ? 0.56 : FaceShape.cover, scale: alone ? 1 : 0.85)
                } else {
                    // Where it is, as the computer's card says.
                    let folders = [store.title(of: pin.space)] + (pin.path ?? "").split(separator: "/").dropLast().map(String.init)
                    FaceCard(ratio: alone ? 0.56 : FaceShape.cover, title: pin.name, sign: pin.kind == "folder" ? "folder" : nil,
                             meta: pin.path == nil ? "" : folders.joined(separator: " › "), large: true) { PinFace(pin: pin) }
                }
            }
            .buttonStyle(CardPress())
            // A file's page does not open out of a card: its id may be the cover's too.
            .modifier(ZoomSource(id: pin.path.map { pin.space + "/" + $0 } ?? pin.space, zoom: pin.kind == "file" ? nil : zoom))
        }
    }

    private func updated(_ update: Update) -> some View {
        NavigationLink(value: Route.collection(update.space.name)) {
            FaceCard(ratio: 2 / 3, title: update.space.title, meta: update.words, large: true) {
                if let file = update.face { FileFace(space: update.space.name, file: file).far(0.9) }
                else { Cover(space: update.space, scale: 0.9) }
            }
        }
        .buttonStyle(CardPress())
        .accessibilityIdentifier("update")
    }

    @ViewBuilder private func chart(_ card: HomeCard) -> some View {
        if let chart = card.chart, let shape = ChartShape(chart) {
            NavigationLink(value: Route.card(card.id)) { ChartTile(chart: chart, shape: shape) }
                .buttonStyle(CardPress())
                .modifier(ZoomSource(id: "card " + card.id, zoom: zoom))
                .accessibilityIdentifier("chart")
        }
    }

    private func web(_ card: HomeCard) -> some View {
        NavigationLink(value: Route.card(card.id)) {
            WebCard(card: card.id).frame(height: 300).allowsHitTesting(false).inkCard()
        }
        .buttonStyle(CardPress())
        .modifier(ZoomSource(id: "card " + card.id, zoom: zoom))
        .accessibilityIdentifier("card")
    }
}

extension HomePin {
    var route: Route {
        guard let path, !path.isEmpty else { return .collection(space) }
        return kind == "folder" ? .folder(space, path) : .file(space, path)
    }
}

/// A pinned file as itself, a pinned folder as its sign.
private struct PinFace: View {
    let pin: HomePin
    @State private var file: FileItem?
    var body: some View {
        ZStack {
            if let file { FileFace(space: pin.space, file: file) }
            else { Ink.sunk; Glyph(pin.kind == "folder" ? "folder" : pin.kind == "file" ? "note" : "collection", size: 28).foregroundStyle(Ink.ink4) }
        }
        .task(id: pin.path) {
            if pin.kind == "file", let path = pin.path { file = try? await readFile(pin.space, path) }
        }
    }
}

/// What last changed in a collection: on its newest day, which files, one of which shows it.
struct Update: Identifiable {
    let space: SpaceSummary
    let at: Date
    /// None for a collection kept as tables.
    let files: [FileItem]
    var id: String { space.name }
    var face: FileItem? { files.first(where: \.isPicture) ?? files.faces.first }

    /// As many as are worth swiping through, and as many files as are counted.
    private static let most = 4, listed = 100

    static func read(_ spaces: [SpaceSummary]) async -> [Update] {
        let newest = spaces.filter { $0.changedAtMs != nil }.sorted { ($0.changedAtMs ?? 0) > ($1.changedAtMs ?? 0) }.prefix(most)
        let read = await withTaskGroup(of: Update.self) { group in
            for space in newest { group.addTask { await Update(space) } }
            return await group.reduce(into: []) { $0.append($1) }
        }
        return read.sorted { $0.at == $1.at ? $0.id < $1.id : $0.at > $1.at }
    }

    private init(_ space: SpaceSummary) async {
        let request = ListFiles(space: space.name, limit: Self.listed, deep: true, sort: "modified", descending: true)
        let changed = space.inPlace == nil ? [] : (try? await listing(request))?.files ?? []
        let at = changed.first?.changed ?? Date(timeIntervalSince1970: (space.changedAtMs ?? 0) / 1000)
        self.space = space
        self.at = at
        files = Array(changed.prefix { Calendar.current.isDate($0.changed, inSameDayAs: at) })
    }

    /// "Updated 11:37 · 15 photos", counting the kind most of them are, as a collection's own page does; only when, for a
    /// collection kept as tables and for more files than are counted.
    var words: String {
        let when = t("ios.syncedAt", Dates.when(at))
        guard !files.isEmpty, files.count < Self.listed else { return when }
        for (kind, unit) in [("image", "photos"), ("note", "notes")] {
            let count = files.count { $0.kind == kind }
            if count * 2 > files.count { return when + " · " + t("collections.count", count, unit) }
        }
        return when + " · " + t("collections.folderFiles", files.count)
    }
}

func placeGlyph(_ type: String) -> String {
    switch type {
    case "webdav": return "nas"
    case "disk", "folder": return "computer"
    default: return "drive"
    }
}

struct Plugin: Decodable {
    struct Capabilities: Decodable { var cards: [Card] }
    struct Card: Decodable { var id: String }
    var id: String
    var installed: Bool
    var platforms: [String: String]
    var capabilities: Capabilities
    /// The ids Home knows its cards by: `plugin:<id>`, or `plugin:<id>:<card>` for a plugin with several.
    var cardIds: [String] { capabilities.cards.map { $0.id == "card" ? "plugin:\(id)" : "plugin:\(id):\($0.id)" } }
}
