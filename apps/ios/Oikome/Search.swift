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

/// Search: one field over everything the data center holds, or over the collection it was opened in, the hits grouped
/// by the collection they live in. Its cross is the way out, to where it was opened.
struct SearchView: View {
    @Environment(Store.self) private var store
    static let recentKey = "recentSearches"
    @AppStorage(recentKey) private var recentSaved = ""
    @FocusState private var typing: Bool
    @State private var hits: [SearchHit] = []
    /// What `hits` answer.
    @State private var answered: Ask?
    /// How many searches were begun: only the last one's answer counts.
    @State private var begun = 0
    /// The collections to choose from: those with the words in them.
    @State private var places: [String] = []
    @State private var failure: Failure?
    /// An answer is taking long enough to say so.
    @State private var slow = false
    @State private var position = ScrollPosition(edge: .top)
    @State private var scrolled = false
    /// How much of the screen's foot is taken: by the keyboard, else by the home indicator, 34 pt at most.
    @State private var foot: CGFloat = 0

    /// The most hits home gives at once.
    private static let most = 100

    private struct Ask: Encodable, Equatable {
        var query: String
        var collection: String?
        var limit = SearchView.most
    }

    private var recent: [String] { recentSaved.split(separator: "\n").map(String.init) }
    private var ask: Ask { Ask(query: store.query.trimmingCharacters(in: .whitespaces), collection: store.searchIn) }
    /// Words can't be looked for now, which is then said in the place of the hits.
    private var away: Bool { store.status.state == "offline" && hits.isEmpty && !ask.query.isEmpty }

    var body: some View {
        let ask = ask
        ScrollView {
            VStack(alignment: .leading, spacing: 32) {
                if !away { OfflineNotice().padding(.horizontal, 20) }
                if store.searchIn != nil || places.count > 1 {
                    let names = places.contains(store.searchIn ?? "") ? places : [store.searchIn].compactMap(\.self) + places
                    TextTabs(tabs: [("", t("ios.all"))] + names.map { ($0, store.title(of: $0)) },
                             selection: Binding { store.searchIn ?? "" } set: { store.searchIn = $0.isEmpty ? nil : $0 })
                }
                if ask.query.isEmpty { start } else { results(ask) }
            }
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollPosition($position)
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 0 } action: { scrolled = $1 }
        .scrollDismissesKeyboard(.immediately)
        .background(Ink.paper)
        .safeAreaInset(edge: .top, spacing: 0) {
            Hairline().opacity(scrolled ? 1 : 0).background(Ink.paper, ignoresSafeAreaEdges: .top)
        }
        .modifier(Foot {
            SearchBar(prompt: store.searchIn.map { t("collections.searchInNamed", store.title(of: $0)) } ?? t("ios.searchFor"),
                      typing: $typing) { remember(ask.query) }
                .padding(.horizontal, 21).padding(.bottom, foot > 34 ? 8 : 21 - foot)
        })
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { foot = $0 }
        .navigationTitle(t("palette.title"))
        .toolbar(.hidden, for: .navigationBar, .tabBar)
        .onChange(of: store.tab, initial: true) { typing = store.tab == .search && store.query.isEmpty }
        // Opening a hit puts the keyboard away; it would come back with the page, over the hits.
        .onChange(of: store.paths[.search, default: []].isEmpty) { typing = false }
        .onChange(of: ask) { position.scrollTo(edge: .top) }
        .onChange(of: store.status.connected) { if store.status.connected, answered != ask || failure != nil { again() } }
        .task(id: ask) { await search(ask) }
    }

    /// Before any words: what was searched for last, and the collections to search in.
    @ViewBuilder private var start: some View {
        if !recent.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionHeader(title: t("ios.recentSearches")) {
                    Button { recentSaved = "" } label: { Text(t("ios.clear")).font(.oSub).foregroundStyle(Ink.ink2).frame(minHeight: 44) }
                }
                CardList(items: recent.map(Words.init), inset: 52) { item in
                    Button { store.query = item.id; typing = false } label: {
                        HStack(spacing: 12) {
                            Glyph("search", size: 20).foregroundStyle(Ink.ink2)
                            Text(item.id).font(.oBody).foregroundStyle(Ink.ink).lineLimit(1)
                            Spacer()
                        }
                        .padding(.horizontal, 20).frame(minHeight: 48).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        if store.searchIn == nil, !store.mine.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionHeader(title: t("ios.searchInCollection"))
                CardList(items: Array(store.mine.sorted { ($0.changedAtMs ?? 0) > ($1.changedAtMs ?? 0) }.prefix(6))) { c in
                    Button { store.searchIn = c.name } label: { CollectionRow(space: c) { Glyph("search", size: 18).foregroundStyle(Ink.ink4) } }
                        .buttonStyle(CardPress())
                }
            }
        }
    }

    private struct Words: Identifiable { let id: String }

    @ViewBuilder private func results(_ ask: Ask) -> some View {
        let q = ask.query
        let found = hits.filter { ask.collection == nil || $0.collection == ask.collection }
        let groups = Dictionary(grouping: found, by: \.collection).sorted { $0.key.localizedStandardCompare($1.key) == .orderedAscending }
        // Home stopped at its most: there may be more in each.
        let cut = hits.count >= Self.most
        if away {
            instead("computer", t("ios.cantReach", store.homeName), note: t("mobile.offlineNext")) {
                if answered == ask {
                    Button { answered = nil; again() } label: {
                        Text(t("common.retry")).font(.oSub).foregroundStyle(Ink.ink).padding(.horizontal, 20).frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(CardPress())
                } else {
                    searching.frame(minHeight: 44)
                }
            }
        } else if let failure {
            // How home stands with this iPhone is said above.
            if store.status.connected { Unreachable(failure: failure) }
        } else if slow, answered != ask {
            searching.padding(.horizontal, 20)
        } else if groups.isEmpty, answered == ask {
            if let collection = ask.collection {
                instead("search", t("palette.nothingIn", q, store.title(of: collection))) {
                    Button { store.searchIn = nil } label: { MoreLabel(t("palette.open_")) }.buttonStyle(CardPress())
                }
            } else {
                instead("search", t("palette.nothing", q), note: t("ios.tryOtherWords", store.homeName)) {}
            }
        }
        ForEach(groups, id: \.key) { name, found in
            VStack(alignment: .leading, spacing: 8) {
                if ask.collection == nil {
                    SectionHeader(title: store.title(of: name)) {
                        if !cut { Text(found.count.formatted()).font(.oSub).foregroundStyle(Ink.ink2) }
                    }
                }
                let shown = ask.collection != nil || found.count == 5 ? found : Array(found.prefix(4))
                CardList(items: shown) { hit in row(hit, q) }
                if found.count > shown.count {
                    Button { store.searchIn = name } label: { MoreLabel(cut ? t("collections.showMore") : t("ios.showAll", found.count)) }
                        .buttonStyle(.plain).padding(.horizontal, 20)
                }
            }
        }
    }

    /// What stands in the place of hits when there are none.
    private func instead(_ glyph: String, _ words: String, note: String = "", @ViewBuilder then: () -> some View) -> some View {
        VStack(spacing: 8) {
            Glyph(glyph, size: 32).foregroundStyle(Ink.ink4)
            Sentence(words, color: Ink.ink).font(.oTitle)
            if !note.isEmpty { Sentence(note).font(.oSmall) }
            then()
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity).padding(.top, 80).padding(.horizontal, 20)
    }

    private var searching: some View {
        HStack(spacing: 8) {
            ProgressView()
            Text(t("palette.searching")).font(.oSub).foregroundStyle(Ink.ink2)
        }
        .accessibilityElement(children: .combine)
    }

    private func row(_ hit: SearchHit, _ q: String) -> some View {
        // A collection made by Save To keeps its files in a table of its own, where a path found is that file.
        let saved = hit.table == "_oikome_files"
        let path = hit.table == "files" ? hit.key?.first
            : saved && hit.column == "path" && !hit.excerpt.contains("…") ? hit.excerpt : nil
        let notes = store.previews[hit.collection]?.kind == .memos
        let opens = path.map { Route.file(hit.collection, $0) } ?? (saved ? .collection(hit.collection) : .table(hit.collection, hit.table))
        return NavigationLink(value: opens) {
            HStack(alignment: .top, spacing: 12) {
                HitThumb(space: hit.collection, path: path, mark: notes ? "note" : "table")
                VStack(alignment: .leading, spacing: 4) {
                    if let path {
                        // Found by its title, it goes by that.
                        let titled = hit.column == "title"
                        Text(highlight(titled ? hit.excerpt : (path as NSString).lastPathComponent, q)).font(.oTitle).foregroundStyle(Ink.ink).lineLimit(1)
                        if !titled && hit.excerpt != path {
                            Text(highlight(words(hit, path, q), q)).font(.oSmall).foregroundStyle(Ink.ink2).lineLimit(2)
                        }
                        if path.contains("/") {
                            HStack(spacing: 4) {
                                Glyph("folder", size: 14).foregroundStyle(Ink.ink2)
                                MetaLine(parts: [(path as NSString).deletingLastPathComponent])
                            }
                        }
                    } else {
                        // A row has no name: what was found is its line, then the table and the column it is in.
                        Text(highlight(hit.words, q)).font(.oSub).foregroundStyle(Ink.ink).lineLimit(3)
                        if !notes { MetaLine(parts: [hit.table, columnLabel(hit.column)]) }
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 20).padding(.vertical, 8).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .simultaneousGesture(TapGesture().onEnded { remember(q) })
    }

    /// What was found in a file, as words: a note's without its Markdown signs, a CSV file's cells from the found one on.
    private func words(_ hit: SearchHit, _ path: String, _ q: String) -> String {
        switch (path as NSString).pathExtension.lowercased() {
        case "md", "markdown": return Markdown.plain(hit.words.replacing(/(^|\s)(#{1,6}|>)\s/, with: " "))
        case "csv":
            let text = hit.excerpt
            let found = q.split(separator: " ").compactMap { text.range(of: $0, options: .caseInsensitive)?.lowerBound }.min() ?? text.startIndex
            let start = text[..<found].lastIndex { $0.isWhitespace || ",\"".contains($0) }.map { text.index(after: $0) } ?? text.startIndex
            return (CSV.parse(String(text[start...])).first ?? []).filter { !$0.isEmpty }.joined(separator: " · ")
        default: return hit.words
        }
    }

    /// The same words once more.
    private func again() { Task { await search(ask) } }

    private func search(_ ask: Ask) async {
        begun += 1
        let mine = begun
        slow = false
        guard !ask.query.isEmpty else { hits = []; places = []; answered = nil; failure = nil; return }
        let typed = ask.query != answered?.query
        // A word is asked for once it is typed, a collection at once.
        if typed { try? await Task.sleep(for: .milliseconds(250)) }
        guard mine == begun else { return }
        let waiting = Task { try await Task.sleep(for: .seconds(1)); if mine == begun { slow = true } }
        defer { waiting.cancel() }
        let found: [SearchHit]
        var problem: Failure?
        do { found = try await Core.call("search", ask, as: SearchResults.self).hits }
        catch { found = []; problem = error as? Failure ?? Failure(code: "internal", message: error.localizedDescription) }
        guard mine == begun else { return }
        hits = found; failure = problem; answered = ask
        // Within one collection the others found before stay to choose from, until the words change.
        if ask.collection == nil {
            places = Set(hits.map(\.collection)).sorted { $0.localizedStandardCompare($1) == .orderedAscending }
        } else if typed { places = [] }
    }

    private func remember(_ q: String) {
        guard !q.isEmpty else { return }
        recentSaved = ([q] + recent.filter { $0 != q }).prefix(5).joined(separator: "\n")
    }

    /// The matched words in ink on a faint wash; no color.
    private func highlight(_ text: String, _ q: String) -> AttributedString {
        var s = AttributedString(text)
        for word in q.split(separator: " ") {
            var from = s.startIndex
            while let r = s[from...].range(of: String(word), options: .caseInsensitive) {
                s[r].foregroundColor = Ink.ink
                s[r].backgroundColor = Ink.ink.opacity(0.08)
                from = r.upperBound
            }
        }
        return s
    }
}

/// The field in the place of the bar it opened from, and beside it the cross, the one way out. Its measures are those of
/// the bar's own search in the apps that have one: 48 pt high, 8 pt apart and above the keyboard.
private struct SearchBar: View {
    let prompt: String
    let typing: FocusState<Bool>.Binding
    let submit: () -> Void
    @Environment(Store.self) private var store
    var body: some View {
        @Bindable var store = store
        HStack(spacing: 8) {
            HStack(spacing: 8) {
                Glyph("search", size: 20).foregroundStyle(Ink.ink)
                TextField(prompt, text: $store.query, prompt: Text(prompt).foregroundStyle(Ink.ink2))
                    .font(.oBody).foregroundStyle(Ink.ink).tint(Ink.ink)
                    .focused(typing).submitLabel(.search).onSubmit(submit)
                    .autocorrectionDisabled().textInputAutocapitalization(.never)
                    .accessibilityAddTraits(.isSearchField).accessibilityIdentifier("search")
                if !store.query.isEmpty {
                    Button { store.query = ""; typing.wrappedValue = true } label: {
                        Image(systemName: "xmark.circle.fill").font(.system(size: 17)).foregroundStyle(Ink.ink4)
                            .frame(width: 44, height: 48).contentShape(Rectangle())
                    }
                    .accessibilityLabel(t("ios.clear")).padding(.trailing, -14)
                }
            }
            .padding(.horizontal, 14).frame(minHeight: 48)
            .contentShape(Capsule()).onTapGesture { typing.wrappedValue = true }
            .modifier(Glass(shape: Capsule()))
            Button { store.leaveSearch() } label: { Glyph("close", size: 20).foregroundStyle(Ink.ink).frame(width: 48, height: 48).contentShape(Circle()) }
                .modifier(Glass(shape: Circle()))
                .accessibilityLabel(t("common.close")).accessibilityIdentifier("close")
        }
    }
}

/// A bar at a page's foot; from iOS 26 on, what scrolls under it fades out.
private struct Foot<Bar: View>: ViewModifier {
    @ViewBuilder let bar: () -> Bar
    func body(content: Content) -> some View {
        if #available(iOS 26, *) { content.safeAreaBar(edge: .bottom, spacing: 0, content: bar) }
        else { content.safeAreaInset(edge: .bottom, spacing: 0, content: bar) }
    }
}

/// The system's glass; before iOS 26, its frosted material.
private struct Glass<Edge: InsettableShape>: ViewModifier {
    let shape: Edge
    func body(content: Content) -> some View {
        if #available(iOS 26, *) { content.glassEffect(.regular.interactive(), in: shape) }
        else { content.background(.regularMaterial, in: shape).overlay(shape.strokeBorder(Ink.line, lineWidth: 0.5)) }
    }
}

/// A hit's picture: a photo's thumbnail, else the glyph of the file's kind, or of the rows it is one of.
struct HitThumb: View {
    let space: String
    let path: String?
    var mark = "table"
    @State private var image: UIImage?
    /// The pictures home keeps thumbnails of, told by their names as the computer's search tells them
    /// (`IMAGE_FORMATS` in `packages/screens/src/palette.tsx`).
    private static let pictures: Set<String> = ["jpg", "jpeg", "png", "gif", "webp"]
    private var ext: String { ((path ?? "") as NSString).pathExtension.lowercased() }
    var body: some View {
        ZStack {
            if let image { Image(uiImage: image).resizable().scaledToFill() }
            else { Ink.sunk; Glyph(path == nil ? mark : glyph(extension: ext), size: 18).foregroundStyle(Ink.ink2) }
        }
        .frame(width: 44, height: 44)
        .clipShape(RoundedRectangle(cornerRadius: Ink.thumb, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Ink.thumb, style: .continuous).strokeBorder(Ink.line2, lineWidth: 1))
        .task(id: path) { if let path, Self.pictures.contains(ext) { image = await Thumbs.shared.image(space, path) } }
    }
}
