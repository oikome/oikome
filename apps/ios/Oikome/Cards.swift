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

/// Height over width of a file's face: a picture keeps its shape (its thumbnail's), a note grows with its words.
@MainActor
enum FaceShape {
    /// A collection's or a folder's cover: three to a phone's height.
    static let cover: CGFloat = 0.684

    static func ratio(_ space: String, _ file: FileItem) -> CGFloat {
        var r: CGFloat
        // A table's head and rows, three at most, 26 points each.
        let table = { (lines: Int) in (32 + 26 * CGFloat(min(lines, 4))) / 174 }
        if file.isWorkbook {
            r = table(4)
        } else if file.hasPicture, let size = Thumbs.shared.cached(space, file.path)?.size, size.width > 0 {
            r = size.height / size.width
        } else {
            switch file.view {
            case "image": r = 0.75
            case "read", "source":
                // Lines of 22 Latin letters or 11 Chinese characters, eight at most, under a title.
                let width = (file.text ?? "").unicodeScalars.prefix(200).reduce(0) { $0 + ($1.value > 0x2E80 ? 2 : 1) }
                r = (64 + 19 * CGFloat(min(width / 22 + 1, 8))) / 174
            case "table": r = table(file.text?.split(separator: "\n").count ?? 4)
            case "pdf": r = 1.3
            default: r = 1
            }
        }
        return min(max(r, 0.56), 1.5)
    }
}

/// A thing as its face, its name and one quiet line under it: a collection's name is set larger than a file's. The face
/// is a picture of what is in it, so it is not read aloud.
struct FaceCard<Face: View>: View {
    var ratio = FaceShape.cover
    var title: String?
    /// A sign before the name.
    var sign: String?
    var meta = ""
    var large = false
    /// A photo needs no line around it.
    var line = true
    @ViewBuilder let face: Face
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Color.clear
                .aspectRatio(1 / ratio, contentMode: .fit)
                .overlay { face.accessibilityHidden(true) }
                .paperEdge(Ink.card, line: line)
            VStack(alignment: .leading, spacing: 2) {
                if let title {
                    HStack(spacing: 4) {
                        if let sign { Glyph(sign, size: 16) }
                        Text(title).font(large ? .oTitle : .oLabel)
                            .lineLimit((large || sign != nil) && !typeSize.isAccessibilitySize ? 1 : 2)
                    }
                    .foregroundStyle(Ink.ink)
                }
                if !meta.isEmpty { Text(meta).font(large ? .oSub : .oSmall).foregroundStyle(Ink.ink2).lineLimit(typeSize.isAccessibilitySize ? 2 : 1) }
            }
        }
        .contentShape(Rectangle())
    }
}

/// A file shown as itself. A note's name is on its face already, and a photo without a title has none worth reading,
/// so under them is only when; any other file goes by its name.
struct FileCard: View {
    let space: String
    let file: FileItem
    /// Fixed height over width, for rows where faces line up; nil keeps the file's own shape.
    var ratio: CGFloat? = nil

    var body: some View {
        FaceCard(ratio: ratio ?? FaceShape.ratio(space, file), title: title, meta: meta, line: !file.isPicture) {
            FileFace(space: space, file: file)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel([file.caption, meta].joined(separator: ", "))
    }

    private var title: String? {
        if file.isPicture { return file.givenTitle }
        return file.kind == "note" ? nil : file.name
    }

    private var meta: String {
        file.isPicture ? file.place?.components(separatedBy: ",").first ?? file.whenText : Dates.when(file.changed)
    }
}

/// A file as it looks: the photo, the note's opening, the table's first rows, a document's thumbnail.
struct FileFace: View {
    let space: String
    let file: FileItem
    var body: some View {
        Group {
            if file.isWorkbook {
                WorkbookFace(space: space, file: file)
            } else if file.hasPicture {
                PictureFace(space: space, file: file, fill: file.isPicture)
            } else if file.kind != "dataset", file.view == "table" {
                TableFileFace(space: space, file: file)
            } else if file.view == "read" || file.view == "source" {
                NoteFace(title: file.title ?? file.name, text: file.text ?? "")
            } else {
                KindFace(file: file)
            }
        }
        // A picture of the file: its words keep their size among the cards.
        .dynamicTypeSize(.large)
    }
}

extension View {
    /// A face seen from further off: laid out as large as its place is at `scale` 1, then drawn at `scale`.
    func far(_ scale: CGFloat) -> some View {
        GeometryReader { place in
            frame(width: place.size.width / scale, height: place.size.height / scale)
                .scaleEffect(scale, anchor: .topLeading)
                .frame(width: place.size.width, height: place.size.height, alignment: .topLeading)
        }
    }
}

/// A table file's face: its first rows as home reads them. Until they come, and when home cannot be asked, the lines
/// the index kept of it (a head and three rows), or its kind where it kept none.
struct TableFileFace: View {
    let space: String
    let file: FileItem
    @Environment(Store.self) private var store
    @State private var rows: Rows?
    var body: some View {
        ZStack {
            if let rows, !rows.columns.isEmpty { TableFace(rows: rows.face) }
            else if let text = file.text, !text.isEmpty {
                TableFace(rows: CSV.parse(text, separator: file.content.format == "tsv" ? "\t" : ","))
            } else { KindFace(file: file) }
        }
        .task(id: file.modifiedMs) { rows = await store.rows(ofTable: file.path, in: space) }
    }
}

/// A workbook's face: the first rows of its first sheet where home has made a table of it, else the picture iOS
/// makes of the file.
struct WorkbookFace: View {
    let space: String
    let file: FileItem
    @Environment(Store.self) private var store
    @State private var rows: Rows?
    @State private var read = false
    var body: some View {
        ZStack {
            if let rows { TableFace(rows: rows.face) }
            else if !read { Ink.raised }
            else if file.madeFace { PictureFace(space: space, file: file, fill: false) }
            else { KindFace(file: file) }
        }
        .task(id: file.path) {
            rows = await store.rows(ofWorkbook: file.path, in: space)
            read = true
        }
    }
}

/// Nothing of the file to show here: which kind of file it is.
struct KindFace: View {
    let file: FileItem
    var body: some View {
        ZStack {
            Ink.raised
            VStack(spacing: 8) {
                Glyph(glyph(file), size: 28).foregroundStyle(Ink.ink4)
                Text((file.content.format.isEmpty ? file.ext : file.content.format).uppercased())
                    .font(.oSmall).foregroundStyle(Ink.ink2).lineLimit(1)
            }
            .padding(8)
        }
    }
}

/// A picture of the file: the photo itself, a document's thumbnail from home, or the picture iOS makes of it. A file
/// iOS makes none of after all says which kind it is.
struct PictureFace: View {
    let space: String
    let file: FileItem
    var fill: Bool
    @State private var image: UIImage?
    @State private var none = false
    var body: some View {
        ZStack {
            Ink.raised
            if let image {
                Image(uiImage: image).resizable().aspectRatio(contentMode: fill ? .fill : .fit)
            } else if none, !file.hasThumb {
                KindFace(file: file)
            } else {
                Glyph(glyph(file), size: 28).foregroundStyle(Ink.ink4)
            }
        }
        .task(id: file.path) {
            image = Thumbs.shared.cached(space, file.path)
            if image == nil { image = await Thumbs.shared.image(space, file); none = image == nil }
        }
    }
}

/// A note's face: its name and the opening lines, set like a page that goes on below.
struct NoteFace: View {
    let title: String
    let text: String
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.sans(15, Font.heavy)).foregroundStyle(Ink.ink).lineLimit(2)
            Text(Markdown.plain(excerpt)).font(.oSmall).foregroundStyle(Ink.ink2).lineSpacing(3)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(16)
        .frame(minHeight: 0, maxHeight: .infinity, alignment: .topLeading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .mask {
            VStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: 40)
            }
        }
        .background(Ink.raised)
    }

    /// Its words without its headings and the signs that start Markdown lines, as the computer's covers show them; a
    /// table's rows without their rules.
    private var excerpt: String {
        // Home ends a cut note with "…"; here its last line fades.
        text.trimmingCharacters(in: ["…"]).split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !["#", "![", "```", "~~~"].contains(where: $0.hasPrefix) && !$0.allSatisfy { "|-: ".contains($0) } }
            .map { $0.replacing(/^(?:>\s?|[-*+]\s+(?:\[[ xX]\]\s+)?|\d+[.)]\s+)/, with: "") }
            .map { $0.hasPrefix("|") ? $0.split(separator: "|").map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " · ") : $0 }
            .prefix(12).joined(separator: "\n")
    }
}

/// A table's face: what its rows are about and a figure or a day of each, as many whole rows as there is room for.
struct TableFace: View {
    let rows: [[String]]
    private static let line: CGFloat = 26

    var body: some View {
        GeometryReader { place in
            let shown = columns(wide: place.size.width > 300)
            let room = max(Int((place.size.height - 20) / Self.line), 1)
            let years = shown.filter { column in
                let cells = rows.dropFirst().compactMap { column < $0.count ? $0[column] : nil }
                return Set(cells.prefix(room).map { $0.prefix(4) }).count > 1 && kind(column) == .day || cells.allSatisfy { (1900...2100).contains(Int($0) ?? 0) }
            }
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 0) {
                ForEach(Array(rows.prefix(room).enumerated()), id: \.offset) { index, row in
                    if index > 0 { Hairline(color: Ink.line2) }
                    let cells = ForEach(Array(shown.enumerated()), id: \.element) { place, column in
                        let cell = column < row.count ? row[column] : ""
                        let text = Text(index == 0 ? columnLabel(cell) : Self.short(cell, year: years.contains(column))).font(.oSmall)
                            .foregroundStyle(index == 0 ? Ink.ink2 : Ink.ink).lineLimit(1).fixedSize()
                        if place == 0 { fading(text) } else { text.gridColumnAlignment(place == shown.count - 1 ? .trailing : .leading) }
                    }
                    Group {
                        // Of two columns, the second's name does not take room from the words below the first's.
                        if index == 0, shown.count == 2 { HStack(spacing: 12) { cells } } else { GridRow { cells } }
                    }
                    .frame(height: Self.line - 1)
                }
            }
            .padding(.horizontal, 16).padding(.top, 10)
        }
        .background(Ink.raised)
    }

    private enum Kind { case words, figure, day, empty }

    private func kind(_ column: Int) -> Kind {
        let cells = rows.dropFirst().compactMap { column < $0.count && !$0[column].isEmpty ? $0[column] : nil }
        if cells.isEmpty { return .empty }
        if cells.allSatisfy({ $0.prefixMatch(of: /\d{4}-\d{2}\b/) != nil }) { return .day }
        return cells.allSatisfy { Double($0.replacing(/[,%\s]/, with: "")) != nil } ? .figure : .words
    }

    /// The first column of words, then the first of figures, else of days; a wide face has the day between them.
    private func columns(wide: Bool) -> [Int] {
        let head = rows.first ?? []
        let kinds = head.indices.map { index in
            // What numbers the rows is not a figure.
            let name = head[index].lowercased()
            return name == "id" || name.hasSuffix("_id") ? Kind.empty : kind(index)
        }
        let first: (Kind) -> Int? = { kinds.firstIndex(of: $0) }
        guard let lead = first(.words) ?? first(.day) ?? first(.figure) ?? head.indices.first else { return [] }
        let rest = [first(.figure), first(.day), kinds.indices.first { $0 != lead && kinds[$0] == .words }].compactMap { $0 }.filter { $0 != lead }
        return [lead] + (wide ? Array(rest.prefix(2).reversed()) : Array(rest.prefix(1)))
    }

    /// Dates as "Nov 20", as "Nov 2025" in a column of several years, and figures with their separators unless they are
    /// years: a face is a glance, the table itself has the cell.
    private static func short(_ cell: String, year: Bool) -> String {
        if cell.first?.isNumber == true, let day = Dates.date(cell) {
            return year ? day.formatted(.dateTime.year().month(.abbreviated)) : Dates.day(day)
        }
        // What starts with a 0 is a code.
        if !year, cell.prefixMatch(of: /0\d/) == nil, Double(cell) != nil, let figure = Decimal(string: cell) {
            return figure.formatted(.number.precision(.fractionLength(cell.split(separator: ".").dropFirst().first?.count ?? 0)))
        }
        return cell
    }
}

/// A line of words that takes the width there is: longer words fade out instead of ending in dots.
func fading(_ text: some View) -> some View {
    Color.clear.frame(maxWidth: .infinity)
        .overlay(alignment: .leading) { text }
        .mask {
            HStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .leading, endPoint: .trailing).frame(width: 16)
            }
        }
}

/// Two columns of equal width, each thing at its own height and in the shorter column.
struct Waterfall<Item: Identifiable, Card: View>: View {
    let items: [Item]
    /// Height over width of an item's face.
    let shape: (Item) -> CGFloat
    @ViewBuilder let card: (Item) -> Card

    var body: some View {
        let columns = split()
        HStack(alignment: .top, spacing: 12) {
            ForEach(0..<2, id: \.self) { column in
                LazyVStack(alignment: .leading, spacing: 24) {
                    ForEach(columns[column]) { card($0) }
                }
                .frame(maxWidth: .infinity, alignment: .top)
            }
        }
        .padding(.horizontal, 20)
    }

    private func split() -> [[Item]] {
        var columns: [[Item]] = [[], []]
        var heights: [CGFloat] = [0, 0]
        for item in items {
            let column = heights[0] <= heights[1] ? 0 : 1
            columns[column].append(item)
            heights[column] += shape(item) + 0.35
        }
        return columns
    }
}

/// A titled row of cards to swipe through: they share the page's width when all fit, else each keeps its own and the
/// next one shows at the edge.
struct Shelf<Item: Identifiable, Card: View>: View {
    let items: [Item]
    let width: CGFloat
    @ViewBuilder let card: (Item) -> Card
    private static var gap: CGFloat { 12 }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(alignment: .top, spacing: Self.gap) {
                ForEach(items) { item in
                    card(item).containerRelativeFrame(.horizontal) { room, _ in
                        max(width, (room - Self.gap * CGFloat(items.count - 1)) / CGFloat(items.count))
                    }
                }
            }
            .scrollTargetLayout()
        }
        .contentMargins(.horizontal, 20, for: .scrollContent)
        .scrollTargetBehavior(.viewAligned)
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        // The cards' shadows fall outside the row.
        .scrollClipDisabled()
    }
}

/// A file card that opens the file, with the view-only long-press menu.
struct FileCardLink: View {
    let space: String
    let file: FileItem
    var ratio: CGFloat? = nil
    /// Only its picture, cut square.
    var square = false
    @Environment(\.zoom) private var zoom
    var body: some View {
        NavigationLink(value: route(space, file)) {
            if square {
                Color.clear.aspectRatio(1, contentMode: .fit).overlay { PictureFace(space: space, file: file, fill: true) }
                    .clipShape(RoundedRectangle(cornerRadius: Ink.thumb, style: .continuous))
                    .accessibilityElement().accessibilityLabel([file.caption, file.whenText].filter { !$0.isEmpty }.joined(separator: ", "))
            } else {
                FileCard(space: space, file: file, ratio: ratio)
            }
        }
        .buttonStyle(CardPress())
        .modifier(ZoomSource(id: space + "/" + file.path, zoom: zoom))
        .contextMenu { ItemMenu(space: space, file: file) }
        .accessibilityIdentifier("file")
    }
}

/// Text tabs over the content, the chosen one in ink and underlined.
struct TextTabs: View {
    let tabs: [(id: String, label: String)]
    @Binding var selection: String
    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 20) {
                ForEach(tabs, id: \.id) { tab in
                    let on = tab.id == selection
                    Button { selection = tab.id } label: {
                        Text(tab.label).font(on ? .oLabel : .oSub).foregroundStyle(on ? Ink.ink : Ink.ink2)
                            .frame(minHeight: 44)
                            .overlay(alignment: .bottom) { Rectangle().fill(on ? Ink.ink : .clear).frame(height: 2) }
                            .contentShape(Rectangle())
                            .fixedSize()
                    }
                    .buttonStyle(CardPress())
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .padding(.horizontal, 20)
        }
        .overlay(alignment: .bottom) { Hairline(color: Ink.line2) }
    }
}
