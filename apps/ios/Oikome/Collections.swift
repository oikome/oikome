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

struct CollectionsView: View {
    @Environment(Store.self) private var store
    @Environment(\.zoom) private var zoom
    @AppStorage("collectionsSort") private var sort = "name"
    @AppStorage("collectionsLayout") private var layout = "covers"
    @State private var place = "all"
    private static let shared = "shared"

    private var shown: [SpaceSummary] {
        let all = sort == "name" ? store.collections : store.collections.sorted { ($0.changedAtMs ?? 0) > ($1.changedAtMs ?? 0) }
        return places.isEmpty || place == "all" ? all : all.filter { place == Self.shared ? $0.shared : !$0.shared && store.place(of: $0) == place }
    }

    /// Where the collections live, as on the computer's Collections: all, each place, then what others share. None
    /// when the owner's are all in one place.
    private var places: [(id: String, label: String)] {
        let own = store.places
        guard own.count > 1 else { return [] }
        return [("all", t("ios.all"))] + own.map { ($0, $0) } + (store.sharedWithYou.isEmpty ? [] : [(Self.shared, t("ios.sharedWithYou"))])
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                OfflineNotice().padding(.horizontal, 20)
                if !places.isEmpty { TextTabs(tabs: places, selection: $place) }
                if store.syncedAt != nil && store.collections.isEmpty {
                    Text(t("ios.noCollections", store.homeName)).font(.oSub).foregroundStyle(Ink.ink2).padding(.horizontal, 20)
                }
                switch layout {
                case "list": list
                case "large": covers(columns: 1)
                default: covers(columns: 2)
                }
            }
            .padding(.top, 8).padding(.bottom, 32)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Ink.paper)
        .navigationTitle(t("nav.collections")).toolbarTitleDisplayMode(.inlineLarge)
        .refreshable { await store.refresh() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Picker(t("ios.sortBy"), selection: $sort) {
                        Text(t("collections.sorts.name")).tag("name")
                        Text(t("collections.sorts.changed")).tag("changed")
                    }
                    LayoutPicker(layout: $layout, large: true)
                } label: { Glyph("more", size: 24) }
                .accessibilityLabel(t("ios.sortAndView"))
            }
        }
    }

    private func covers(columns: Int) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12, alignment: .top), count: columns), spacing: 24) {
            ForEach(shown) { c in
                NavigationLink(value: Route.collection(c.name)) { CollectionCard(space: c, scale: columns == 1 ? 1 : 0.85) }.buttonStyle(CardPress())
                    .modifier(ZoomSource(id: c.name, zoom: zoom))
                    .accessibilityIdentifier("collection")
            }
        }
        .padding(.horizontal, 20)
    }

    private var list: some View {
        CardList(items: shown) { c in
            NavigationLink(value: Route.collection(c.name)) {
                CollectionRow(space: c) { Chevron() }
            }
            .buttonStyle(CardPress())
            .accessibilityIdentifier("collection")
        }
    }
}

/// A collection in a list: its picture, name and how much it holds, then what a tap does.
struct CollectionRow<Mark: View>: View {
    let space: SpaceSummary
    @ViewBuilder let mark: Mark
    @Environment(Store.self) private var store
    var body: some View {
        HStack(spacing: 12) {
            Cover(space: space, small: true).frame(width: 44, height: 44).clipShape(RoundedRectangle(cornerRadius: Ink.thumb, style: .continuous))
            VStack(alignment: .leading, spacing: 4) {
                Text(space.title).font(.oTitle).foregroundStyle(Ink.ink).lineLimit(1)
                MetaLine(parts: collectionFacts(space, store))
            }
            Spacer(minLength: 0)
            mark
        }
        .padding(.horizontal, 20).padding(.vertical, 8).contentShape(Rectangle())
    }
}

/// What a collection's list row and page say of it: how much it holds, and where when it could be in more than one
/// place; one shared with you, by whom and until when.
@MainActor
func collectionFacts(_ c: SpaceSummary, _ store: Store) -> [String] {
    if c.shared {
        return [t("ios.from", c.fromName ?? t("activity.unknown")),
                c.expiresAt.map { t("ios.until", Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .omitted)) } ?? ""]
    }
    return [store.previews[c.name]?.words ?? "", store.places.count > 1 ? store.place(of: c) : ""].filter { !$0.isEmpty }
}

struct LayoutPicker: View {
    @Binding var layout: String
    var large = false
    var squares = false
    var body: some View {
        Picker(t("ios.viewAs"), selection: $layout) {
            Label { Text(t("collections.layouts.covers")) } icon: { Glyph("grid") }.tag("covers")
            if large { Label { Text(t("ios.largeCovers")) } icon: { Glyph("photo") }.tag("large") }
            if squares { Label { Text(t("ios.squares")) } icon: { Glyph("squares") }.tag("squares") }
            Label { Text(t("collections.layouts.list")) } icon: { Glyph("rows") }.tag("list")
        }
    }
}

/// A collection as a cover of what is inside it, its name and how much it holds beneath; one shared with you, whose.
struct CollectionCard: View {
    let space: SpaceSummary
    var ratio = FaceShape.cover
    var scale: CGFloat = 1
    @Environment(Store.self) private var store
    var body: some View {
        FaceCard(ratio: ratio, title: space.title, meta: collectionFacts(space, store).first ?? "", large: true) {
            Cover(space: space, scale: scale)
        }
    }
}

/// A collection's cover shows what is inside it, not an icon: its newest pictures, its notes as they were written,
/// else its first files as they look or its table's first rows.
struct Cover: View {
    let space: SpaceSummary
    /// How large its faces are drawn.
    var scale: CGFloat = 1
    /// A mark beside a name: a picture stays a picture, anything else shows what kind it is.
    var small = false
    @Environment(Store.self) private var store
    var body: some View {
        let preview = store.previews[space.name] ?? Preview()
        Group {
            switch preview.kind {
            case .photos: Collage(space: space.name, files: Array(preview.cover.prefix(small ? 1 : 3)), scale: scale)
            case .files where space.shared && !small: NamesFace(files: preview.cover).far(scale)
            case .notes, .files:
                if small { mark(preview.cover.first.map { glyph($0) } ?? "collection") }
                else { Collage(space: space.name, files: pages(preview.cover), scale: scale) }
            case .memos where small: mark("note")
            case .memos: MemoFace(rows: preview.rows, memo: preview.memo).far(scale)
            case .table where small: mark("table")
            case .table: TableFace(rows: preview.rows?.face ?? []).far(scale)
            case .empty: ZStack { Ink.sunk; Glyph("collection", size: small ? 18 : 28).foregroundStyle(Ink.ink4) }
            }
        }
        .dynamicTypeSize(.large)
        .task(id: space.changedAtMs) { await store.preview(of: space) }
    }

    /// Its first files as pages side by side, one that is a picture in the large place. On a small cover, and of tables
    /// anywhere, pages beside each other are too narrow to say anything: only the first is shown.
    private func pages(_ files: [FileItem]) -> [FileItem] {
        let first = Array(files.prefix(3))
        let pictures = first.filter { $0.hasPicture && !$0.isWorkbook }, rest = first.filter { !$0.hasPicture || $0.isWorkbook }
        return Array((pictures + rest).prefix(scale < 1 || first.allSatisfy { $0.isWorkbook || $0.view == "table" } ? 1 : 3))
    }

    private func mark(_ name: String) -> some View {
        ZStack { Ink.sunk; Glyph(name, size: 18).foregroundStyle(Ink.ink2) }
    }
}

/// What a contact's folder holds, by name: the files themselves are not shared.
struct NamesFace: View {
    let files: [FileItem]
    private static let line: CGFloat = 26
    var body: some View {
        GeometryReader { place in
            VStack(alignment: .leading, spacing: 0) {
                ForEach(files.prefix(max(Int((place.size.height - 20) / Self.line), 1))) { file in
                    HStack(spacing: 8) {
                        Glyph(glyph(file), size: 14).foregroundStyle(Ink.ink2)
                        fading(Text(file.caption).font(.oSmall).foregroundStyle(Ink.ink).fixedSize())
                    }
                    .frame(height: Self.line)
                }
            }
            .padding(.horizontal, 16).padding(.top, 10)
        }
        .background(Ink.raised)
    }
}

/// Up to three files as they look, cut so that each count fills the cover: one whole, two side by side, one large
/// beside two.
struct Collage: View {
    let space: String
    let files: [FileItem]
    var scale: CGFloat = 1
    private static let gap: CGFloat = 2
    var body: some View {
        GeometryReader { place in
            HStack(spacing: Self.gap) {
                switch files.count {
                case 0: Ink.sunk
                case 1: face(files[0], scale)
                case 2: face(files[0], scale * 0.875); face(files[1], scale * 0.875)
                default:
                    face(files[0], scale * 0.875).frame(width: (place.size.width * 0.61).rounded())
                    VStack(spacing: Self.gap) { face(files[1], scale * 0.875); face(files[2], scale * 0.875) }
                }
            }
        }
        .background(Ink.paper)
    }

    private func face(_ file: FileItem, _ scale: CGFloat) -> some View {
        Color.clear.overlay { FileFace(space: space, file: file).far(scale) }.clipped()
    }
}

/// Notes kept as rows: the first of them, its day and its words.
struct MemoFace: View {
    let rows: Rows?
    let memo: (text: Int, when: Int?)?
    var body: some View {
        let row = rows?.rows.first ?? []
        let day = memo?.when.flatMap { $0 < row.count ? Dates.date(row[$0] ?? "") : nil }
        NoteFace(title: day.map(Dates.dated) ?? "", text: memo.flatMap { $0.text < row.count ? row[$0.text] : nil } ?? "")
    }
}

// MARK: - Inside a collection

struct CollectionView: View {
    let space: String
    @Environment(Store.self) private var store
    var body: some View {
        if let c = store.collection(space), c.inPlace != nil, !c.shared {
            FolderView(space: space, folder: "")
        } else {
            TablesView(space: space)
        }
    }
}

/// What a folder's page lays out: its folders, then every file as itself, whatever kind it is.
private enum Tile: Identifiable {
    case folder(FileFolder), file(FileItem)
    var id: String {
        switch self {
        case .folder(let folder): "folder " + folder.name
        case .file(let file): file.path
        }
    }
}

/// A collection is a folder: its folders first, then its files. One of photos opens on its newest, in full; any other
/// opens on its name and goes straight to what is in it.
struct FolderView: View {
    let space: String
    let folder: String
    @Environment(Store.self) private var store
    @Environment(\.zoom) private var zoom
    @AppStorage("folderLayout") private var chosen = ""
    /// Whether it holds many photos and none has a title: they say as much close together.
    @State private var plain = false
    @State private var folders: [FileFolder] = []
    @State private var files: [FileItem] = []
    @State private var total = 0
    @State private var picture: FileItem?
    @State private var loaded = false
    @State private var failure: Failure?
    @State private var showInfo = false
    @State private var pastCover = false

    private static let page = 60
    private var layout: String { chosen.isEmpty ? plain ? "squares" : "covers" : chosen }
    private var title: String { folder.isEmpty ? store.title(of: space) : (folder as NSString).lastPathComponent }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                let meta = meta.filter { !$0.isEmpty }.joined(separator: " · ")
                if let picture {
                    NavigationLink(value: Route.photo(space, picture.path)) {
                        PhotoCover(space: space, picture: picture, title: title, lines: [meta])
                    }
                    .buttonStyle(CardPress()).padding(.horizontal, 20)
                } else {
                    Text(meta).font(.oSub).foregroundStyle(Ink.ink2).padding(.horizontal, 20)
                }
                if let stopped = store.sources.first(where: { $0.space == space && $0.stopped }) { SourceNotice(source: stopped).padding(.horizontal, 20) }
                if !loaded || failure != nil { Unreachable(failure: failure) }
                else if folders.isEmpty && files.isEmpty {
                    Text(t("collections.emptyFolder")).font(.oSub).foregroundStyle(Ink.ink2).padding(.horizontal, 20)
                }
                if layout == "list" {
                    VStack(spacing: 0) {
                        CardList(items: folders) { f in
                            NavigationLink(value: Route.folder(space, path(f))) { FolderRow(folder: f) }.buttonStyle(CardPress())
                        }
                        CardList(items: files) { file in
                            NavigationLink(value: route(space, file)) { FileRow(space: space, file: file) }
                                .buttonStyle(CardPress())
                                .contextMenu { ItemMenu(space: space, file: file) }
                        }
                    }
                } else {
                    if layout == "squares" {
                        tiles(folders.map(Tile.folder))
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 3), spacing: 4) {
                            ForEach(files.filter(\.isPicture)) { FileCardLink(space: space, file: $0, square: true) }
                        }
                        .padding(.horizontal, 20)
                        tiles(files.filter { !$0.isPicture }.map(Tile.file))
                    } else {
                        tiles(folders.map(Tile.folder) + files.map(Tile.file))
                    }
                }
                if files.count < total {
                    ProgressView().frame(maxWidth: .infinity).task(id: files.count) { await more() }
                }
            }
            .padding(.top, picture == nil ? 0 : 8).padding(.bottom, 32)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Ink.paper)
        // The cover says the name until the bar is over it.
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > $0.containerSize.width - 120 } action: { _, now in
            pastCover = now
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(picture == nil ? .large : .inline)
        // No pull to refresh: a pull down at the top of a page that zoomed open takes it back to where it came from.
        .task(id: store.syncedAt) { await load() }
        .toolbar {
            if picture != nil {
                ToolbarItem(placement: .principal) {
                    Text(title).font(.sans(17, Font.heavy)).foregroundStyle(Ink.ink).lineLimit(1)
                        .opacity(pastCover ? 1 : 0).animation(.easeOut(duration: 0.2), value: pastCover)
                        .accessibilityHidden(true)
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    LayoutPicker(layout: Binding { layout } set: { chosen = $0 }, squares: files.contains(where: \.isPicture))
                } label: { Glyph("more", size: 24) }
                .accessibilityLabel(t("ios.viewAs"))
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button { showInfo = true } label: { Glyph("info", size: 24) }.accessibilityLabel(t("ios.collectionInfo"))
            }
        }
        .sheet(isPresented: $showInfo) { CollectionInfoSheet(space: space) }
    }

    @ViewBuilder private func tiles(_ items: [Tile]) -> some View {
        if !items.isEmpty {
            Waterfall(items: items, shape: shape) { tile in
                switch tile {
                case .folder(let f): folderCard(f)
                case .file(let file): FileCardLink(space: space, file: file)
                }
            }
        }
    }

    private func path(_ f: FileFolder) -> String { folder.isEmpty ? f.name : folder + "/" + f.name }

    private func shape(_ tile: Tile) -> CGFloat {
        switch tile {
        case .folder: FaceShape.cover
        case .file(let file): FaceShape.ratio(space, file)
        }
    }

    private var meta: [String] {
        guard let c = store.collection(space) else { return [] }
        if !folder.isEmpty { return [t("ios.inCollection", c.title)] }
        let changed = c.shared ? nil : c.changedAtMs.map { t("ios.edited", Dates.when(Date(timeIntervalSince1970: $0 / 1000))) }
        return collectionFacts(c, store) + [changed ?? ""]
    }

    private func load() async {
        // What it opens on is known before the page is drawn, so that nothing moves.
        if folder.isEmpty, let c = store.collection(space) {
            let preview = await store.preview(of: c)
            picture = preview.kind == .photos && !preview.mixed ? preview.cover.first(where: \.hasThumb) : nil
        }
        do {
            let page = try await listing(ListFiles(space: space, folder: folder.isEmpty ? nil : folder, limit: Self.page))
            await Thumbs.shared.preload(space, page.files)
            folders = page.folders; files = page.files; total = page.total; failure = nil
            plain = total > 20 && files.allSatisfy { $0.isPicture && $0.givenTitle == nil }
        } catch let error as Failure {
            failure = error
        } catch {}
        loaded = true
    }

    private func more() async {
        guard let page = try? await listing(ListFiles(space: space, folder: folder.isEmpty ? nil : folder, offset: files.count, limit: Self.page))
        else { return }
        await Thumbs.shared.preload(space, page.files)
        files += page.files.filter { new in !files.contains { $0.path == new.path } }
        total = page.total
    }

    private func folderCard(_ f: FileFolder) -> some View {
        NavigationLink(value: Route.folder(space, path(f))) {
            FaceCard(title: f.name, sign: "folder", meta: t("ios.items", f.files)) { FolderFace(space: space, folder: f) }
        }
        .buttonStyle(CardPress())
        .modifier(ZoomSource(id: space + "/" + path(f), zoom: zoom))
        .accessibilityIdentifier("folder")
    }
}

/// A folder's face: one of its files as a page lying in it, chosen as the computer's covers choose: a picture, else a
/// note's opening or a table's first rows.
struct FolderFace: View {
    let space: String
    let folder: FileFolder
    var body: some View {
        ZStack {
            Ink.sunk
            if let shown = folder.cover.first(where: \.hasThumb) ?? folder.cover.first(where: \.hasFace) {
                FileFace(space: space, file: shown).far(0.85)
                    .clipShape(UnevenRoundedRectangle(topLeadingRadius: Ink.thumb, topTrailingRadius: Ink.thumb, style: .continuous))
                    .background {
                        UnevenRoundedRectangle(topLeadingRadius: Ink.thumb, topTrailingRadius: Ink.thumb, style: .continuous)
                            .fill(Ink.raised).shadow(color: Ink.ink.opacity(0.08), radius: 6, y: 2)
                    }
                    .padding([.horizontal, .top], 16)
            } else {
                Glyph("folder", size: 28).foregroundStyle(Ink.ink4)
            }
        }
    }
}

/// A source that has stopped: what it filled may be behind. The page of what it filled does not name it again.
struct SourceNotice: View {
    let source: Source
    var opens = false
    @Environment(Store.self) private var store
    var body: some View {
        Notice(warning: opens ? t("ios.sourceStopped", source.name) : t("ios.stopped"), note: t("ios.fixOnComputer", store.homeName), opens: opens)
    }
}

/// Why what a page is for isn't there: home can't be reached, said as soon as the app knows, or the read was refused.
struct Unreachable: View {
    let failure: Failure?
    @Environment(Store.self) private var store
    var body: some View {
        Group {
            // Being out of reach passes; anything else is for the owner to see to.
            if store.status.paired, store.status.state == "offline" || failure?.reason == "unreachable" {
                Notice(title: t("ios.cantReach", store.homeName), note: t("mobile.offlineNext")) { ConnectionDot(connected: false, size: 12) }
            } else if let failure {
                Notice(warning: Failure.words(failure))
            }
        }
        .padding(.horizontal, 20)
    }
}

/// A collection that is not a folder at home: one kept as tables (a source's), each listed or the only one opened; a copy
/// made by Save To, which keeps files and opens as the folder it is; a contact's, whose files are listed.
struct TablesView: View {
    let space: String
    @Environment(Store.self) private var store
    @State private var tables: [TableSummary] = []
    @State private var files: [SharedFile] = []
    @State private var more = false
    @State private var saved = false
    @State private var failure: Failure?
    @State private var loaded = false
    @State private var showInfo = false
    @State private var shown: SharedFile?

    private static let page = 100

    var body: some View {
        Group {
            if saved {
                FolderView(space: space, folder: "")
            } else if files.isEmpty, tables.count == 1 {
                TableScreen(source: .table(space, tables[0].name), title: store.title(of: space), collection: true)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        if let c = store.collection(space) { MetaLine(parts: collectionFacts(c, store), font: .oSub).padding(.horizontal, 20) }
                        if let stopped = store.sources.first(where: { $0.space == space && $0.stopped }) { SourceNotice(source: stopped).padding(.horizontal, 20) }
                        if !loaded || failure != nil { Unreachable(failure: failure) }
                        else if tables.isEmpty && files.isEmpty {
                            Text(t("collections.emptyFolder")).font(.oSub).foregroundStyle(Ink.ink2).padding(.horizontal, 20)
                        }
                        LazyVStack(spacing: 0) {
                            CardList(items: files) { shared in file(shared) }
                            if more {
                                ProgressView().frame(maxWidth: .infinity).padding(16).task(id: files.count) { try? await list(from: files.count) }
                            } else {
                                CardList(items: rest) { table in
                                    NavigationLink(value: Route.table(space, table.name)) { row(table) }
                                        .buttonStyle(CardPress())
                                        .accessibilityIdentifier("file")
                                }
                            }
                        }
                    }
                    .padding(.bottom, 32)
                }
                .background(Ink.paper)
                .navigationTitle(store.title(of: space))
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { showInfo = true } label: { Glyph("info", size: 24) }.accessibilityLabel(t("ios.collectionInfo"))
                    }
                }
                .sheet(isPresented: $showInfo) { CollectionInfoSheet(space: space) }
                .sheet(item: $shown) { InfoSheet.file(space, $0.file, store) }
            }
        }
        .task(id: store.syncedAt) {
            do {
                let all = try await Core.call("list_tables", SpaceRef(space: space), as: [TableSummary].self)
                saved = all.contains { $0.name == "_oikome_files" }
                if store.collection(space)?.shared == true, all.contains(where: { $0.name == "files" }) { try await list(from: 0) }
                tables = all.filter { !$0.name.hasPrefix("_") }
                failure = nil
            } catch let error as Failure { failure = error } catch {}
            loaded = true
        }
    }

    /// The tables that are no file's own.
    private var rest: [TableSummary] {
        let named = Set(files.compactMap(\.table))
        return files.isEmpty ? tables : tables.filter { $0.name != "files" && !named.contains($0.name) }
    }

    private func list(from offset: Int) async throws {
        let rows = try await Core.call("read_rows", ReadRows(space: space, table: "files", limit: Self.page, offset: offset), as: Rows.self)
        files = Array(files.prefix(offset)) + rows.sharedFiles
        more = rows.rows.count == Self.page
    }

    /// A table opens on its rows and a note on its words. Of any other file only what the list says of it is shared.
    private func file(_ shared: SharedFile) -> some View {
        Group {
            if let table = shared.table, tables.contains(where: { $0.name == table }) {
                NavigationLink(value: Route.table(space, table)) { FileRow(space: space, file: shared.file, listed: true) }
            } else if shared.file.kind == "note" {
                NavigationLink(value: Route.sharedNote(space, shared.file)) { FileRow(space: space, file: shared.file, listed: true) }
            } else {
                Button { shown = shared } label: { FileRow(space: space, file: shared.file, listed: true, opens: false) }
            }
        }
        .buttonStyle(CardPress())
        .accessibilityIdentifier("file")
    }

    private func row(_ table: TableSummary) -> some View {
        HStack(spacing: 12) {
            TableGlyph().frame(width: 44, height: 44).clipShape(RoundedRectangle(cornerRadius: Ink.thumb, style: .continuous))
            VStack(alignment: .leading, spacing: 4) {
                Text(table.name).font(.oTitle).foregroundStyle(Ink.ink)
                MetaLine(parts: [table.rows.map { t("ios.rows", $0) } ?? ""])
            }
            Spacer()
            Chevron()
        }
        .padding(.horizontal, 20).padding(.vertical, 8).contentShape(Rectangle())
    }
}

/// Where a collection lives and who can see it. Read-only: sharing is changed on the computer.
struct CollectionInfoSheet: View {
    let space: String
    @Environment(Store.self) private var store
    @State private var shares: [Share]?

    var body: some View {
        let c = store.collection(space)
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    InfoRows(rows: [
                        (t("ios.info.items"), c?.inPlace.map { "\($0.files)" } ?? ""),
                        (t("collections.factStored"), c.map(store.place(of:)) ?? ""),
                        (t("collections.sorts.changed"), c?.changedAtMs.map { Date(timeIntervalSince1970: $0 / 1000).formatted(date: .abbreviated, time: .shortened) } ?? ""),
                        (t("collections.colSize"), c?.sizeBytes.map { bytes($0) } ?? ""),
                        (t("ios.info.folder"), c?.inPlace?.path ?? ""),
                    ])
                    if c?.shared == false {
                        VStack(alignment: .leading, spacing: 12) {
                            Text(t("collections.factWho")).font(.oSmall).foregroundStyle(Ink.ink2).padding(.horizontal, 36)
                            if let shares {
                                let active = shares.filter { $0.status == "active" }
                                if active.isEmpty {
                                    Text(t("ios.onlyYou")).font(.oSub).padding(.horizontal, 36)
                                } else {
                                    InfoRows(rows: active.map { share in
                                        (share.contactName ?? t("activity.unknown"),
                                         t("ios.until", Date(timeIntervalSince1970: share.expiresAt).formatted(date: .abbreviated, time: .omitted)))
                                    })
                                }
                            }
                            Sentence(t("ios.sharingOnComputer", store.homeName)).font(.oSmall).padding(.horizontal, 36)
                        }
                    }
                }
                .padding(.vertical, 12)
            }
            .background(Ink.paper)
            .navigationTitle(c?.title ?? space).navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { CloseButton() } }
        }
        .presentationDetents([.medium, .large])
        .task { shares = (try? await Core.call("list_shares", ["space": space], as: [Share].self)) ?? [] }
    }
}
