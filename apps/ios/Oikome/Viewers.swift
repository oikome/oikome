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
import PDFKit
import QuickLook
import WebKit

/// A file of a collection, read whole by its path.
func readFile(_ space: String, _ path: String) async throws -> FileItem {
    try await Core.call("read_file", FileRef(space: space, path: path))
}

/// A file known by its path alone, opened as itself once home says what it is.
struct FileOpener: View {
    let space: String
    let path: String
    @Environment(Store.self) private var store
    @State private var file: FileItem?
    @State private var failure: Failure?
    var body: some View {
        Group {
            if let file {
                switch route(space, file) {
                case .photo: PhotoViewer(space: space, start: path)
                case .note: NoteReader(space: space, path: path)
                case .fileTable: TableScreen(source: .file(space, path))
                case .pdf: DocumentScreen(space: space, path: path, pdf: true)
                default: DocumentScreen(space: space, path: path, pdf: false)
                }
            } else {
                Opening(failure: failure).background(Ink.paper)
            }
        }
        .task(id: store.syncedAt) {
            guard file == nil else { return }
            do { file = try await readFile(space, path) } catch let error as Failure { failure = error } catch {}
        }
    }
}

/// A page before its file is there: a turning wheel, or why there is none.
struct Opening: View {
    let failure: Failure?
    @Environment(Store.self) private var store
    var body: some View {
        if failure == nil, store.status.state != "offline" {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollView { Unreachable(failure: failure).padding(.top, 20) }
        }
    }
}

// MARK: - Photos

/// A photo on paper with its caption under it, like a printed page; tap for the photo alone, as it is while two fingers
/// or a double tap enlarge it. Swipes through the pictures of its folder.
struct PhotoViewer: View {
    let space: String
    let start: String
    var zoom: Namespace.ID?
    @Environment(Store.self) private var store
    @State private var photos: [FileItem] = []
    /// Whether `photos` are all the folder's pictures, so that one can be said to be the third of twelve.
    @State private var counted = false
    @State private var current = ""
    @State private var bare = false
    @State private var showInfo = false
    @State private var failure: Failure?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let photo = photos.first { $0.path == current }
        let index = (photos.firstIndex { $0.path == current } ?? 0) + 1
        TabView(selection: $current) {
            ForEach(photos) { p in
                VStack(spacing: 0) {
                    Spacer(minLength: 0)
                    FullPicture(space: space, file: p, shown: p.path == current, alone: $bare) { dismiss() }
                        .layoutPriority(bare ? 1 : 0)
                    if !bare {
                        VStack(alignment: .leading, spacing: 4) {
                            if let title = p.givenTitle { Text(title).font(.oTitle).foregroundStyle(Ink.ink) }
                            Group {
                                let facts = [p.taken.map(Dates.readable), p.place].compactMap { $0 }
                                if !facts.isEmpty { Text(facts.joined(separator: " · ")) }
                                Text(store.title(of: space))
                            }
                            .font(.oSub).foregroundStyle(Ink.ink2)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 20).padding(.vertical, 16)
                    }
                    Spacer(minLength: 0)
                }
                .background { Color.clear.contentShape(Rectangle()).onTapGesture { withAnimation(.easeOut(duration: 0.2)) { bare.toggle() } } }
                .tag(p.path)
            }
        }
        .tabViewStyle(.page(indexDisplayMode: .never))
        .overlay(alignment: .top) { if photos.isEmpty { Unreachable(failure: failure).padding(.top, 20) } }
        .background(bare ? Color.black : Ink.paper)
        .ignoresSafeArea(edges: bare ? .all : [])
        .modifier(ZoomIn(id: space + "/" + (current.isEmpty ? start : current), zoom: zoom))
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarHidden(bare)
        .statusBarHidden(bare)
        .toolbar {
            if let photo {
                if counted, photos.count > 1 {
                    ToolbarItem(placement: .principal) {
                        Text(t("ios.indexOf", index, photos.count)).font(.oSub).foregroundStyle(Ink.ink2)
                    }
                }
                FileToolbar(space: space, file: photo, showInfo: $showInfo)
            }
        }
        .sheet(isPresented: $showInfo) {
            if let photo { InfoSheet.file(space, photo, store) }
        }
        .task(id: store.syncedAt) {
            guard photos.isEmpty else { return }
            current = start
            let folder = (start as NSString).deletingLastPathComponent
            // Every kind is listed: a RAW file a plugin shows is a picture too, and no kind of its own.
            // shortcut: the folder's first 1,000 files, the most one listing gives; a picture after them opens alone, and none is counted. Page the listing once folders that long are common.
            let listed = try? await listing(ListFiles(space: space, folder: folder.isEmpty ? nil : folder, limit: 1000))
            let found = (listed?.files ?? []).filter(\.isPicture)
            if found.contains(where: { $0.path == start }) {
                photos = found
                counted = listed.map { $0.files.count >= $0.total } ?? false
            } else {
                do { photos = [try await readFile(space, start)] } catch let error as Failure { failure = error } catch {}
            }
        }
    }
}

/// A picture at full size: its thumbnail at once, then the picture itself.
struct FullPicture: View {
    let space: String
    let file: FileItem
    /// Whether it is the page on the screen, not one swiped past.
    let shown: Bool
    @Binding var alone: Bool
    let close: () -> Void
    @Environment(Store.self) private var store
    @State private var image: UIImage?
    @State private var failure: Failure?
    var body: some View {
        Group {
            if let image { ZoomingPicture(image: image, label: file.caption, shown: shown, alone: $alone, close: close) }
            else if failure != nil || store.status.state == "offline" { Unreachable(failure: failure) }
            else { ProgressView().frame(maxWidth: .infinity, minHeight: 200) }
        }
        .task(id: file.path) {
            image = Thumbs.shared.cached(space, file.path)
            let operation = file.preview != nil ? "file_preview" : "file_original"
            do {
                let reply = try await Core.device(operation, FileRef(space: space, path: file.path))
                if let full = UIImage(data: reply.body) { image = full }
            } catch let error as Failure { failure = error } catch {}
            if image == nil { image = await Thumbs.shared.image(space, file.path) }
        }
    }
}

/// A picture that two fingers or a double tap enlarge, as far as the computer's viewer does. On paper it keeps its own
/// shape; alone it has the whole screen.
private struct ZoomingPicture: UIViewRepresentable {
    let image: UIImage
    let label: String
    let shown: Bool
    @Binding var alone: Bool
    let close: () -> Void

    func makeUIView(context: Context) -> PictureScroll { PictureScroll() }

    func updateUIView(_ view: PictureScroll, context: Context) {
        view.picture.image = image
        view.picture.accessibilityLabel = label
        view.tapped = { withAnimation(.easeOut(duration: 0.2)) { alone.toggle() } }
        view.enlarging = { if !alone { withAnimation(.easeOut(duration: 0.2)) { alone = true } } }
        view.closing = close
        if !alone || !shown, view.zoomScale > 1 { view.setZoomScale(1, animated: shown) }
        view.setNeedsLayout()
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: PictureScroll, context: Context) -> CGSize? {
        let room = proposal.replacingUnspecifiedDimensions(by: image.size)
        return alone ? room : image.size.fitted(in: room)
    }
}

private extension CGSize {
    func fitted(in room: CGSize) -> CGSize {
        let scale = min(room.width / width, room.height / height)
        return CGSize(width: width * scale, height: height * scale)
    }
}

/// The scroll view a picture is enlarged in: at scale 1 the picture is fitted, and it stays in the middle until it is
/// larger than the view.
private final class PictureScroll: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    let picture = UIImageView()
    var tapped: () -> Void = {}
    var enlarging: () -> Void = {}
    var closing: () -> Void = {}
    private var wasFitted = true

    override init(frame: CGRect) {
        super.init(frame: frame)
        delegate = self
        contentInsetAdjustmentBehavior = .never
        // The page keeps clear of the screen's top and foot; an enlarged picture goes on under them.
        clipsToBounds = false
        maximumZoomScale = 4
        pinchGestureRecognizer?.addTarget(self, action: #selector(pinched))
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        picture.isAccessibilityElement = true
        picture.accessibilityTraits = .image
        picture.accessibilityIdentifier = "picture"
        addSubview(picture)
        let twice = UITapGestureRecognizer(target: self, action: #selector(tappedTwice))
        twice.numberOfTapsRequired = 2
        let once = UITapGestureRecognizer(target: self, action: #selector(tappedOnce))
        once.require(toFail: twice)
        addGestureRecognizer(twice)
        addGestureRecognizer(once)
    }

    required init?(coder: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let size = picture.image?.size, size.width > 0, size.height > 0, bounds.width > 0, bounds.height > 0 else { return }
        let fitted = size.fitted(in: bounds.size)
        if picture.bounds.size != fitted {
            picture.bounds.size = fitted
            contentSize = CGSize(width: fitted.width * zoomScale, height: fitted.height * zoomScale)
        }
        maximumZoomScale = max(4, size.width / fitted.width)
        picture.center = CGPoint(x: contentSize.width / 2, y: contentSize.height / 2)
        let side = max(0, (bounds.width - contentSize.width) / 2), top = max(0, (bounds.height - contentSize.height) / 2)
        contentInset = UIEdgeInsets(top: top, left: side, bottom: top, right: side)
    }

    /// An enlarged picture follows the fingers before its page does; at its edge the picture beside it still comes.
    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        zoomScale > 1 && (gesture == panGestureRecognizer || gesture == pinchGestureRecognizer) && !(other.view is UIScrollView)
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }

    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        alwaysBounceVertical = zoomScale > 1
        if isZooming, zoomScale > 1 { enlarging() }
    }

    @objc private func tappedOnce() { tapped() }

    /// Closing the fingers on a fitted picture closes its page, as on any page that zoomed open.
    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        if pinch.state == .began { wasFitted = zoomScale < 1.01 }
        if pinch.state == .ended, wasFitted, pinch.scale < 0.9 { closing() }
    }

    /// Three times the fitted size, or the picture's own when that is smaller, with the place tapped in the middle.
    @objc private func tappedTwice(_ tap: UITapGestureRecognizer) {
        guard zoomScale == 1 else { return setZoomScale(1, animated: true) }
        guard let page = window.map({ $0.bounds.inset(by: $0.safeAreaInsets).size }), let size = picture.image?.size else { return }
        let place = tap.location(in: picture)
        let fitted = size.fitted(in: page)
        let scale = min(3, size.width / fitted.width)
        guard scale > 1 else { return }
        enlarging()
        func start(_ place: CGFloat, _ length: CGFloat, _ page: CGFloat) -> CGFloat {
            length < page ? (length - page) / 2 : max(0, min(place * length - page / 2, length - page))
        }
        let offset = CGPoint(x: start(place.x / picture.bounds.width, fitted.width * scale, page.width),
                             y: start(place.y / picture.bounds.height, fitted.height * scale, page.height))
        UIView.animate(withDuration: 0.3) {
            self.zoomScale = scale
            self.contentOffset = offset
            self.layoutIfNeeded()
        }
    }
}

// MARK: - Notes

struct NoteReader: View {
    let space: String
    let path: String
    /// The note itself when a contact shares it: there is nothing to read from home, and no file to pass on.
    var shared: FileItem?
    @Environment(Store.self) private var store
    @State private var read: FileItem?
    @State private var failure: Failure?
    @State private var showInfo = false
    @State private var pastTitle = false

    private var file: FileItem? { shared ?? read }
    private var name: String { (path as NSString).lastPathComponent }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if file == nil { Unreachable(failure: failure).padding(.horizontal, -20) }
                if let file {
                    let blocks = file.view == "read" ? Markdown.blocks(file.text ?? "") : []
                    // A note says its own name in its first line; one that does not goes by its file's.
                    let own: String? = if case .heading(1, let words)? = blocks.first { Markdown.plain(words) } else { nil }
                    VStack(alignment: .leading, spacing: 8) {
                        Text(own ?? name).font(.oCover).tracking(-0.5).foregroundStyle(Ink.ink).accessibilityAddTraits(.isHeader)
                        MetaLine(parts: [store.title(of: space), t("ios.edited", Dates.when(file.changed))])
                    }
                    if file.view == "read" {
                        MarkdownView(blocks: own == nil ? blocks : Array(blocks.dropFirst()), space: space, base: file.folder)
                    } else {
                        Text(file.text ?? "").font(.oData).foregroundStyle(Ink.ink).textSelection(.enabled)
                    }
                }
            }
            .padding(.horizontal, 20).padding(.top, 8).padding(.bottom, 40)
            .frame(maxWidth: 680, alignment: .leading)
        }
        .background(Ink.paper)
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 40 } action: { _, now in pastTitle = now }
        .navigationTitle(name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            // The page says the name until the bar is over it.
            ToolbarItem(placement: .principal) {
                Text(name).font(.sans(17, Font.heavy)).foregroundStyle(Ink.ink).lineLimit(1)
                    .opacity(pastTitle ? 1 : 0).animation(.easeOut(duration: 0.2), value: pastTitle)
                    .accessibilityHidden(true)
            }
            if let file { FileToolbar(space: space, file: file, original: shared == nil, showInfo: $showInfo) }
        }
        .sheet(isPresented: $showInfo) {
            if let file { InfoSheet.file(space, file, store) }
        }
        .task(id: store.syncedAt) {
            guard file == nil else { return }
            do { read = try await readFile(space, path) } catch let error as Failure { failure = error } catch {}
        }
    }
}

struct FileToolbar: ToolbarContent {
    let space: String
    let file: FileItem
    /// Whether home has the file itself, to pass on.
    var original = true
    @Binding var showInfo: Bool
    @Environment(Store.self) private var store
    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarTrailing) {
            if original {
                Button { Task { await share(space, file, store) } } label: { Image(systemName: "square.and.arrow.up").font(.system(size: 16)) }
                    .accessibilityLabel(t("sharing.share"))
            }
            Button { showInfo = true } label: { Glyph("info", size: 24) }.accessibilityLabel(t("collections.info"))
        }
    }
}

// MARK: - Tables

/// A table as a table: readable column names, numbers in the mono face, sortable, a row opens whole. Rows come from
/// home a page at a time.
struct TableScreen: View {
    enum Source: Hashable {
        case file(String, String)
        case table(String, String)
        /// A sheet of a workbook, read from the table home made of it: the collection, the table, the workbook.
        case sheet(String, String, String)
        var space: String { switch self { case .file(let s, _), .table(let s, _), .sheet(let s, _, _): s } }
        var name: String {
            switch self {
            case .file(_, let p), .sheet(_, _, let p): (p as NSString).lastPathComponent
            case .table(_, let t): t
            }
        }
        /// The file it shows, when it shows one.
        var path: String? { switch self { case .file(_, let p), .sheet(_, _, let p): p; case .table: nil } }
    }

    let source: Source
    var title: String? = nil
    /// The page of a collection kept as one table, not a table opened from somewhere: it says what the collection's
    /// page says.
    var collection = false
    @Environment(Store.self) private var store
    @State private var columns: [Rows.Column] = []
    @State private var rows: [[String]] = []
    @State private var more = true
    @State private var failure: Failure?
    @State private var sortColumn: Int?
    @State private var descending = false
    @State private var openRow: RowRef?
    @State private var file: FileItem?
    @State private var showInfo = false
    /// The table's key, so notes kept as rows are told from a table.
    @State private var key: [String] = []
    @State private var memo: (text: Int, when: Int?)?
    @State private var pastTitle = false

    private static let page = 200

    var body: some View {
        let kinds = columns.indices.map(columnKind)
        Group {
            if let memo { memos(memo) } else { grid(kinds) }
        }
        .background(Ink.paper)
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 40 } action: { _, now in pastTitle = now }
        .navigationTitle(collection ? title ?? source.name : "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 0) {
                    Text(title ?? source.name).font(.sans(17, Font.heavy)).foregroundStyle(Ink.ink).lineLimit(1)
                    if !collection && !columns.isEmpty { Text(size).font(.oSmall).foregroundStyle(Ink.ink2) }
                }
                // A collection's page says its name until the bar is over it.
                .opacity(collection && !pastTitle ? 0 : 1).animation(.easeOut(duration: 0.2), value: pastTitle)
                .accessibilityHidden(collection)
            }
            if let file { FileToolbar(space: source.space, file: file, showInfo: $showInfo) }
            if collection {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showInfo = true } label: { Glyph("info", size: 24) }.accessibilityLabel(t("ios.collectionInfo"))
                }
            }
        }
        .sheet(item: $openRow) { ref in
            InfoSheet(title: rowTitle(ref.index, kinds),
                      rows: columns.indices.map { (columnLabel(columns[$0].name), display(rows[ref.index], $0, kinds[$0])) })
        }
        .sheet(isPresented: $showInfo) {
            if let file { InfoSheet.file(source.space, file, store) } else if collection { CollectionInfoSheet(space: source.space) }
        }
        .task(id: store.syncedAt) {
            guard columns.isEmpty else { return }
            if case .table(let space, let name) = source,
               let tables = try? await Core.call("list_tables", SpaceRef(space: space), as: [TableSummary].self) {
                key = tables.first { $0.name == name }?.key ?? []
            }
            await load()
            if let path = source.path { file = try? await readFile(source.space, path) }
        }
    }

    /// "9 rows · 5 columns"; only the columns until every row has been read.
    private var size: String {
        ((more ? [] : [t("ios.rows", rows.count)]) + [t("ios.columns", columns.count)]).joined(separator: " · ")
    }

    /// What the page of a collection opens on: its name, what it holds, and the source that fills it when that has
    /// stopped. Said here, since a page that scrolls both ways shows no large title.
    @ViewBuilder private var about: some View {
        if collection, let c = store.collection(source.space) {
            let from = store.sources.first { $0.space == c.name }
            VStack(alignment: .leading, spacing: 4) {
                Text(title ?? source.name).font(.oDisplay).tracking(-0.7).foregroundStyle(Ink.ink).accessibilityAddTraits(.isHeader)
                // Notes kept as rows come from a source: its name says where from.
                Text((collectionFacts(c, store) + (memo == nil ? [] : [from.map { t("ios.fromSource", $0.name) } ?? ""])).filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.oSub).foregroundStyle(Ink.ink2)
            }
            if let from, from.stopped { SourceNotice(source: from) }
        }
    }

    private func grid(_ kinds: [ColumnKind]) -> some View {
        let widths = columns.indices.map { width($0, kinds[$0]) }
        let order = sorted(kinds)
        return ScrollView([.vertical, .horizontal]) {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                VStack(alignment: .leading, spacing: 8) {
                    about
                    if columns.isEmpty || failure != nil { Unreachable(failure: failure).padding(.horizontal, -20) }
                }
                .containerRelativeFrame(.horizontal, alignment: .leading) { width, _ in width - 40 }
                .padding(.leading, 10).padding(.bottom, collection ? 16 : 0)
                Section {
                    ForEach(order, id: \.self) { r in
                        Button { openRow = RowRef(index: r) } label: {
                            HStack(spacing: 0) {
                                ForEach(columns.indices, id: \.self) { c in
                                    cell(rows[r], c, kinds[c]).frame(width: widths[c], alignment: kinds[c] == .number ? .trailing : .leading)
                                        .padding(.horizontal, 10)
                                }
                            }
                            .frame(height: 46)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .onAppear { if r == rows.count - 1 && more { Task { await load() } } }
                        Hairline(color: Ink.line2).padding(.leading, 10)
                    }
                } header: {
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(spacing: 0) {
                            ForEach(columns.indices, id: \.self) { c in
                                Button { toggle(c) } label: {
                                    HStack(spacing: 4) {
                                        if kinds[c] == .number { Spacer(minLength: 0) }
                                        Text(columnLabel(columns[c].name)).font(.sans(13, "Medium")).foregroundStyle(Ink.ink2).lineLimit(1)
                                        if sortColumn == c {
                                            Image(systemName: descending ? "chevron.down" : "chevron.up").font(.system(size: 10, weight: .bold))
                                        }
                                        if kinds[c] != .number { Spacer(minLength: 0) }
                                    }
                                    .frame(width: widths[c]).frame(maxHeight: .infinity).padding(.horizontal, 10).contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .frame(height: 44)
                        Hairline().padding(.leading, 10)
                    }
                    .background(Ink.paper)
                }
            }
            .padding(.leading, 10)
            // As wide as its columns, so that its lines run to their end.
            .containerRelativeFrame(.horizontal, alignment: .leading) { room, _ in max(room, widths.reduce(10) { $0 + $1 + 20 }) }
        }
    }

    /// Notes kept as rows (flomo's, say): what was written, each under its day.
    private func memos(_ memo: (text: Int, when: Int?)) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 8) {
                    about
                    if columns.isEmpty || failure != nil { Unreachable(failure: failure).padding(.horizontal, -20) }
                }
                .padding(.horizontal, 20).padding(.bottom, 8)
                ForEach(Array(rows.enumerated()), id: \.offset) { i, row in
                    VStack(alignment: .leading, spacing: 8) {
                        if let when = memo.when, when < row.count, let day = Dates.date(row[when]) {
                            Text(Dates.dated(day)).font(.oSmall).foregroundStyle(Ink.ink2)
                        }
                        Text(Markdown.inline(memo.text < row.count ? row[memo.text] : "")).font(.oBody).foregroundStyle(Ink.ink).lineSpacing(4)
                            .textSelection(.enabled)
                    }
                    .padding(.vertical, 16).padding(.horizontal, 20)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .onAppear { if i == rows.count - 1 && more { Task { await load() } } }
                    Hairline().padding(.horizontal, 20)
                }
            }
            .padding(.bottom, 32)
        }
    }

    private func load() async {
        do {
            let page: Rows
            switch source {
            case .file(let space, let path):
                page = try await Core.call("read_file_rows", ReadFileRows(space: space, path: path, limit: Self.page, offset: rows.count), as: Rows.self)
            case .table(let space, let table), .sheet(let space, let table, _):
                page = try await Core.call("read_rows", ReadRows(space: space, table: table, limit: Self.page, offset: rows.count), as: Rows.self)
            }
            let keep = page.columns.indices.filter { !page.columns[$0].name.hasPrefix("_") }
            if columns.isEmpty {
                columns = keep.map { page.columns[$0] }
                // A file of rows is a table whatever it holds; a table of a collection may be notes.
                if case .table = source {
                    memo = Rows(columns: columns, rows: page.rows.prefix(12).map { row in keep.map { $0 < row.count ? row[$0] : nil } }).memo(key: key)
                }
            }
            rows += page.rows.map { row in keep.map { $0 < row.count ? row[$0] ?? "" : "" } }
            more = page.rows.count == Self.page
            failure = nil
        } catch let error as Failure {
            failure = error; more = false
        } catch { more = false }
    }

    enum ColumnKind { case text, number, date }

    private func columnKind(_ c: Int) -> ColumnKind {
        let type = columns[c].type.lowercased()
        if ["int", "float", "decimal", "double"].contains(where: type.contains) { return .number }
        if type.contains("date") || type.contains("timestamp") { return .date }
        let values = rows.prefix(40).map { c < $0.count ? $0[c] : "" }.filter { !$0.isEmpty }
        if values.isEmpty { return .text }
        if values.allSatisfy({ Double($0) != nil }) { return .number }
        if values.allSatisfy({ Dates.date($0) != nil && $0.first?.isNumber == true }) { return .date }
        return .text
    }

    private func width(_ c: Int, _ kind: ColumnKind) -> CGFloat {
        switch kind {
        case .number: return max(88, CGFloat(columns[c].name.count) * 7.5)
        case .date: return (rows.first.map { c < $0.count && $0[c].count > 10 } ?? false) ? 172 : 120
        case .text:
            let longest = rows.prefix(40).map { c < $0.count ? $0[c].count : 0 }.max() ?? 8
            return min(max(CGFloat(max(longest, columns[c].name.count)) * 7.6, 90), 220)
        }
    }

    private func sorted(_ kinds: [ColumnKind]) -> [Int] {
        guard let c = sortColumn else { return Array(rows.indices) }
        let asc = rows.indices.sorted { a, b in
            let x = c < rows[a].count ? rows[a][c] : "", y = c < rows[b].count ? rows[b][c] : ""
            if kinds[c] == .number { return (Double(x) ?? 0) < (Double(y) ?? 0) }
            return x.localizedStandardCompare(y) == .orderedAscending
        }
        return descending ? asc.reversed() : asc
    }

    private func toggle(_ c: Int) {
        if sortColumn == c { if descending { sortColumn = nil; descending = false } else { descending = true } }
        else { sortColumn = c; descending = false }
    }

    @ViewBuilder private func cell(_ row: [String], _ c: Int, _ kind: ColumnKind) -> some View {
        Text(display(row, c, kind)).font(kind == .text ? .sans(15) : .oData).foregroundStyle(Ink.ink).lineLimit(1)
    }

    private func display(_ row: [String], _ c: Int, _ kind: ColumnKind) -> String {
        let v = c < row.count ? row[c] : ""
        switch kind {
        case .number:
            guard let d = Double(v) else { return v }
            let decimals = v.split(separator: ".").dropFirst().first?.count ?? 0
            return d.formatted(.number.precision(.fractionLength(decimals)))
        case .date:
            let time = v.count > 10 ? " " + String(v.dropFirst(11).prefix(5)) : ""
            return Dates.readable(v) + time
        case .text: return v
        }
    }

    private func rowTitle(_ r: Int, _ kinds: [ColumnKind]) -> String {
        let c = kinds.firstIndex(of: .text) ?? 0
        return c < rows[r].count ? rows[r][c] : ""
    }
}

struct RowRef: Identifiable { let index: Int; var id: Int { index } }

// MARK: - PDF and other files

/// A PDF in PDFKit, any other file in Quick Look, read whole from home first.
struct DocumentScreen: View {
    let space: String
    let path: String
    let pdf: Bool
    @Environment(Store.self) private var store
    @State private var file: FileItem?
    @State private var url: URL?
    @State private var failure: Failure?
    @State private var showInfo = false
    /// The tables home made of a workbook's sheets, and the one shown.
    @State private var sheets: [Sheet] = []
    @State private var sheet = ""
    var body: some View {
        Group {
            if let shown = sheets.first(where: { $0.name == sheet }) ?? sheets.first {
                // A workbook home has made tables of reads as its rows, a sheet at a time.
                TableScreen(source: .sheet(space, shown.name, path)).id(shown.name)
                    .safeAreaInset(edge: .top, spacing: 0) {
                        if sheets.count > 1 {
                            TextTabs(tabs: sheets.map { ($0.name, $0.sheet ?? $0.name) }, selection: $sheet)
                                .background(Ink.paper)
                        }
                    }
            } else {
                document
            }
        }
        .task(id: store.syncedAt) {
            guard url == nil, sheets.isEmpty else { return }
            do {
                let item = try await readFile(space, path)
                file = item
                if item.isWorkbook { sheets = await store.sheets(space, path); sheet = sheets.first?.name ?? "" }
                if sheets.isEmpty { url = try await Originals.file(space, path, version: item.modifiedMs) }
            } catch let error as Failure { failure = error } catch {}
        }
    }

    private var document: some View {
        Group {
            if let url {
                if pdf { PDFKitView(url: url) }
                else if file?.ext == "svg", let drawing = DrawingView(url: url) { drawing }
                else { QuickLookView(url: url) }
            } else {
                Opening(failure: failure)
            }
        }
        .background(Ink.sunk)
        .navigationTitle((path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { if let file { FileToolbar(space: space, file: file, showInfo: $showInfo) } }
        .sheet(isPresented: $showInfo) {
            if let file { InfoSheet.file(space, file, store) }
        }
    }
}

struct PDFKitView: UIViewRepresentable {
    let url: URL
    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.document = PDFDocument(url: url)
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.backgroundColor = UIColor(Ink.sunk)
        view.pageShadowsEnabled = false
        // As wide as the screen, for its words are small as it is; one page from the next by a gap.
        view.pageBreakMargins = UIEdgeInsets(top: 4, left: 0, bottom: 4, right: 0)
        return view
    }
    func updateUIView(_ uiView: PDFView, context: Context) {}
}

/// A drawing (SVG) fitted to the page, where the system's viewer leaves it at its own size in a corner. It is shown
/// as the image of a page with scripts off: as an image a drawing runs no script and loads nothing.
struct DrawingView: UIViewRepresentable {
    private let image: String

    /// Nil for a drawing too large to hand to a page whole.
    init?(url: URL) {
        guard let data = try? Data(contentsOf: url), data.count <= 4 << 20 else { return nil }
        image = data.base64EncodedString()
    }

    /// The drawing as a picture, for its card.
    @MainActor static func picture(of url: URL) async -> UIImage? {
        guard let page = DrawingView(url: url)?.page() else { return nil }
        page.frame = CGRect(x: 0, y: 0, width: 240, height: 240)
        repeat { try? await Task.sleep(for: .milliseconds(50)) } while page.isLoading
        return try? await page.takeSnapshot(configuration: nil)
    }

    func makeUIView(context: Context) -> WKWebView { page() }

    private func page() -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.backgroundColor = .clear
        view.loadHTMLString("""
            <meta name="viewport" content="width=device-width, initial-scale=1">
            <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
            <style>html, body { height: 100%; margin: 0 } body { display: flex; align-items: center; justify-content: center }
            img { width: calc(100% - 40px); height: calc(100% - 40px); object-fit: contain }</style>
            <img src="data:image/svg+xml;base64,\(image)">
            """, baseURL: nil)
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}
}

struct QuickLookView: UIViewControllerRepresentable {
    let url: URL
    func makeCoordinator() -> Source { Source(url: url) }
    func makeUIViewController(context: Context) -> QLPreviewController {
        let c = QLPreviewController()
        c.dataSource = context.coordinator
        return c
    }
    func updateUIViewController(_ c: QLPreviewController, context: Context) {}

    final class Source: NSObject, QLPreviewControllerDataSource {
        let url: URL
        init(url: URL) { self.url = url }
        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }
        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem { url as NSURL }
    }
}
