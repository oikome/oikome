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
import UniformTypeIdentifiers

/// A square picture of a file: its thumbnail from home, or its glyph.
struct Thumb: View {
    let space: String
    let file: FileItem
    var side: CGFloat = 44
    var radius: CGFloat = Ink.thumb
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            if let image {
                if file.isPicture { Image(uiImage: image).resizable().scaledToFill() }
                else { Ink.raised; Image(uiImage: image).resizable().scaledToFit().padding(3) }
            } else if file.kind == "table" {
                TableGlyph()
            } else {
                Ink.sunk
                Glyph(glyph(file), size: side * 0.4).foregroundStyle(Ink.ink2)
            }
        }
        .frame(width: side, height: side)
        .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(Ink.line2, lineWidth: 1))
        .task(id: file.path) { image = await Thumbs.shared.image(space, file) }
    }
}

/// A table file's picture: a ruled grid, drawn in ink.
struct TableGlyph: View {
    var body: some View {
        Canvas { ctx, size in
            let inset: CGFloat = size.width * 0.16
            let rect = CGRect(x: inset, y: inset, width: size.width - inset * 2, height: size.height - inset * 2)
            let rows = 5
            let rowH = rect.height / CGFloat(rows)
            ctx.fill(Path(CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: rowH)), with: .color(Ink.ink.opacity(0.75)))
            for r in 1...rows {
                let y = rect.minY + rowH * CGFloat(r)
                ctx.stroke(Path { $0.move(to: CGPoint(x: rect.minX, y: y)); $0.addLine(to: CGPoint(x: rect.maxX, y: y)) }, with: .color(Ink.line), lineWidth: 0.8)
            }
            for c in 1..<3 {
                let x = rect.minX + rect.width * CGFloat(c) / 3
                ctx.stroke(Path { $0.move(to: CGPoint(x: x, y: rect.minY + rowH)); $0.addLine(to: CGPoint(x: x, y: rect.maxY)) }, with: .color(Ink.line), lineWidth: 0.8)
            }
        }
        .background(Ink.raised)
    }
}

func glyph(_ file: FileItem) -> String {
    switch file.kind {
    case "image": return "photo"
    case "note": return "note"
    case "table", "dataset": return "table"
    default: return glyph(extension: file.ext)
    }
}

/// By a file's extension alone, for a path seen without its listing.
func glyph(extension ext: String) -> String {
    switch ext {
    case "mp4", "mov", "m4v": return "video"
    case "mp3", "m4a", "wav", "aac", "flac": return "audio"
    case "jpg", "jpeg", "png", "heic", "gif", "webp", "tif", "tiff", "svg": return "photo"
    case "csv", "tsv", "parquet", "json", "jsonl", "ndjson", "xlsx", "xls": return "table"
    default: return "note"
    }
}

struct ZoomSource: ViewModifier {
    let id: String
    let zoom: Namespace.ID?
    func body(content: Content) -> some View {
        if let zoom { content.matchedTransitionSource(id: id, in: zoom) } else { content }
    }
}

/// A page opens out of the card it was tapped on.
struct ZoomIn: ViewModifier {
    let id: String
    let zoom: Namespace.ID?
    func body(content: Content) -> some View {
        if let zoom { content.navigationTransition(.zoom(sourceID: id, in: zoom)) } else { content }
    }
}

/// Cards scale to 0.97 under the finger, timed as the web app's buttons press; Reduce Motion drops the animation, as on the web.
struct CardPress: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(reduceMotion ? nil : .timingCurve(0.4, 0, 0.2, 1, duration: 0.1), value: configuration.isPressed)
    }
}

extension View {
    /// A card's edge: Notion's card shadow (0 4px 12px, 8%) in ink, its blur halved for iOS, under Ink's lighter hairline.
    func paperEdge(_ radius: CGFloat, line: Bool = true) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return clipShape(shape)
            .background { shape.fill(Ink.raised).shadow(color: Ink.ink.opacity(0.08), radius: 6, y: 4) }
            .overlay { if line { shape.strokeBorder(Ink.line2, lineWidth: 1) } }
    }
}

/// The card a page opens on: a photo with words on it. The photo fills the top and melts into the color it is
/// remembered by, dark enough for white words.
struct PhotoCover: View {
    let space: String
    let picture: FileItem
    let title: String
    let lines: [String]
    @State private var image: UIImage?
    @State private var tone: Gradient?
    @Environment(\.dynamicTypeSize) private var typeSize

    /// How far down the cover a photo reaches at least, less under large words, and the stretch above its end over which
    /// it is gone.
    private var reach: CGFloat { typeSize.isAccessibilitySize ? 0.5 : 0.7 }
    private static let melting: CGFloat = 0.32

    /// The height the photo takes on a cover of `size`: its own at the cover's width, cut at the sides where that is
    /// too little to fill the top.
    private func height(of image: UIImage, on size: CGSize) -> CGFloat {
        max(size.width * image.size.height / max(image.size.width, 1), size.height * reach)
    }

    var body: some View {
        GeometryReader { geometry in
            let size = geometry.size
            ZStack(alignment: .top) {
                Ink.sunk
                if let image, let tone {
                    let tall = height(of: image, on: size)
                    LinearGradient(gradient: tone, startPoint: .top, endPoint: .bottom)
                    Image(uiImage: image).resizable().scaledToFill().frame(width: size.width, height: tall).clipped()
                        .mask(alignment: .top) {
                            VStack(spacing: 0) {
                                Color.black.frame(height: size.height * (reach - Self.melting))
                                LinearGradient(stops: Self.melt, startPoint: .top, endPoint: .bottom).frame(height: size.height * Self.melting)
                            }
                        }
                }
            }
            .frame(width: size.width, height: size.height, alignment: .top)
            .clipped()
            .task(id: picture.path) {
                guard let first = await Thumbs.shared.image(space, picture) else { return }
                tone = first.tone
                image = first
                if let large = await Thumbs.shared.large(space, picture) { image = large }
            }
        }
        .overlay(alignment: .bottomLeading) {
            VStack(alignment: .leading, spacing: 8) {
                Balanced(lines: 3) { Text(title).font(.oCover).tracking(-0.6).minimumScaleFactor(0.8) }
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(lines.filter { !$0.isEmpty }, id: \.self) { Text($0).font(.oSub).opacity(0.86).lineLimit(1) }
                }
            }
            .foregroundStyle(tone == nil ? Ink.ink : .white)
            .padding(24)
        }
        // Large words need the room that a square leaves to the photo.
        .aspectRatio(typeSize.isAccessibilitySize ? 0.75 : 1, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: Ink.cover, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    /// Smoothstep, so that neither end of the melting shows as an edge.
    private static let melt: [Gradient.Stop] = (0...10).map { step in
        let way = Double(step) / 10
        return .init(color: .black.opacity(1 - way * way * (3 - 2 * way)), location: way)
    }
}

/// Breaks a title into lines of nearly one length, so that no word is left alone on the last: its narrowest width that
/// takes no more lines. One of more than `lines` has the whole width, and is cut there.
struct Balanced: Layout {
    var lines = Int.max
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let text = subviews.first else { return .zero }
        guard let width = proposal.width, width.isFinite, width > 0 else { return text.sizeThatFits(proposal) }
        let height = text.sizeThatFits(.init(width: width, height: nil)).height
        let most = text.sizeThatFits(.unspecified).height * CGFloat(lines)
        guard height <= most + 1 else { return CGSize(width: width, height: most) }
        var narrow = width / 2, wide = width
        while wide - narrow > 1 {
            let middle = (narrow + wide) / 2
            if text.sizeThatFits(.init(width: middle, height: nil)).height > height { narrow = middle } else { wide = middle }
        }
        return CGSize(width: wide, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: .init(bounds.size))
    }
}

extension UIImage {
    /// The color this picture is remembered by: of its hues the one with the most color in it, at the light on which white
    /// words read (WCAG 1.4.6 asks for 7:1, a relative luminance of 0.1) and darker toward the foot. Grey without any.
    var tone: Gradient? {
        let side = 24
        guard let cgImage else { return nil }
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        CGContext(data: &pixels, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)?
            .draw(cgImage, in: CGRect(x: 0, y: 0, width: side, height: side))
        // Red, green and blue as light, each pixel counted by how much color it has, and that count.
        var hues = [SIMD4<Double>](repeating: .zero, count: 12)
        for pixel in stride(from: 0, to: pixels.count, by: 4) {
            let color = pixels[pixel..<pixel + 3].map { Double($0) / 255 }
            var hue: CGFloat = 0
            UIColor(red: color[0], green: color[1], blue: color[2], alpha: 1).getHue(&hue, saturation: nil, brightness: nil, alpha: nil)
            let vivid = (color.max() ?? 0) - (color.min() ?? 0), weight = vivid * vivid + 1e-6
            let light = color.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
            hues[min(Int(hue * 12), 11)] += SIMD4(light[0], light[1], light[2], 1) * weight
        }
        guard let most = hues.max(by: { $0.w < $1.w }) else { return nil }
        let luminance = max(0.2126 * most.x + 0.7152 * most.y + 0.0722 * most.z, 1e-9)
        return Gradient(colors: [0.1, 0.055].map { light in
            Color(.sRGBLinear, red: most.x * light / luminance, green: most.y * light / luminance, blue: most.z * light / luminance)
        })
    }
}

/// A sentence or two of explanation. On two lines they break after a full stop, else after a comma, where both lines
/// then fit; otherwise the lines are about equally long.
struct Sentence: View {
    let text: String
    let color: Color
    init(_ text: String, color: Color = Ink.ink2) { self.text = text; self.color = color }

    /// The text on two lines: between sentences first, the more even first.
    private var halves: [String] {
        guard !text.contains("\n") else { return [] }
        let uneven = { (cut: String.Index) in abs(text.distance(from: text.startIndex, to: cut) * 2 - text.count) }
        let cuts = { (marks: [String]) in
            marks.flatMap { text.ranges(of: $0) }.map(\.upperBound).filter { $0 < text.endIndex }.sorted { uneven($0) < uneven($1) }
        }
        let comma = ["，", "、", ", "].filter { text.contains($0) }.prefix(1)
        return (cuts(["。", "；", ". "]) + cuts(Array(comma))).map {
            text[..<$0].trimmingCharacters(in: .whitespaces) + "\n" + text[$0...]
        }
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            Text(text)
            ForEach(halves, id: \.self) { Text($0) }
            Balanced { Text(text) }
        }
        // Without it the last line is cut where the height offered is a fraction too little.
        .fixedSize(horizontal: false, vertical: true)
        .foregroundStyle(color)
    }
}

/// How things stand, said only while it is worth saying: a sign, what it is, what it means for what is on screen.
/// Crimson only for what needs the owner.
struct Notice<Sign: View>: View {
    let title: String
    var note = ""
    var alert = false
    /// Whether it leads somewhere.
    var opens = false
    @ViewBuilder let sign: Sign
    var body: some View {
        HStack(spacing: 12) {
            sign.frame(width: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(note.isEmpty && !alert ? .oBody : .oTitle).foregroundStyle(alert ? Ink.signal : Ink.ink)
                if !note.isEmpty { Sentence(note).font(.oSub) }
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if opens { Chevron() }
        }
        .padding(.vertical, 12).frame(minHeight: 56)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

extension Notice where Sign == AnyView {
    /// Something the owner has to see to.
    init(warning title: String, note: String = "", opens: Bool = false) {
        self.init(title: title, note: note, alert: true, opens: opens) { AnyView(Glyph("warning", size: 24).foregroundStyle(Ink.signal)) }
    }
}

/// Said at the top of each tab while home can't be reached: what is on screen is from before, and files wait.
struct OfflineNotice: View {
    @Environment(Store.self) private var store
    var body: some View {
        if !store.status.connected {
            Button { store.showComputer = true } label: {
                // Being removed at home, or out of date, is for the owner to put right; being out of reach passes.
                let passes = store.status.state == "offline"
                Notice(title: passes ? t("ios.cantReach", store.homeName) : store.status.why,
                       note: store.syncedAt.map { t("ios.showingFrom", Dates.moment($0)) } ?? "", alert: !passes, opens: true) {
                    ConnectionDot(connected: false, size: 12)
                }
            }
            .buttonStyle(CardPress())
            .accessibilityIdentifier("offline")
        }
    }
}

/// The long-press menu: only what a view-only device can do.
struct ItemMenu: View {
    let space: String
    let file: FileItem
    @Environment(Store.self) private var store
    var body: some View {
        Button { Task { await share(space, file, store) } } label: { Label(t("sharing.share"), systemImage: "square.and.arrow.up") }
        Button { Task { await copy(space, file, store) } } label: { Label(t("common.copy"), systemImage: "doc.on.doc") }
        Button { store.show(space, folder: file.folder) } label: { Label(t("ios.showInCollection"), systemImage: "square.stack") }
    }
}

/// Hand a file's own bytes to the system share sheet.
@MainActor
func share(_ space: String, _ file: FileItem, _ store: Store) async {
    guard let url = await fetch(space, file, store) else { return }
    present(UIActivityViewController(activityItems: [url], applicationActivities: nil))
}

/// Put a file's own bytes on the pasteboard; a note's also as its words, to paste into a message.
@MainActor
func copy(_ space: String, _ file: FileItem, _ store: Store) async {
    guard let url = await fetch(space, file, store), let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return }
    var item: [String: Any] = [(UTType(filenameExtension: file.ext) ?? .data).identifier: data]
    if file.kind == "note" { item[UTType.utf8PlainText.identifier] = String(decoding: data, as: UTF8.self) }
    UIPasteboard.general.setItems([item])
}

/// A file read whole from home, showing how far it is; what went wrong is said.
@MainActor
private func fetch(_ space: String, _ file: FileItem, _ store: Store) async -> URL? {
    guard store.fetching == nil else { return nil }
    store.fetching = 0
    defer { store.fetching = nil }
    do {
        return try await Originals.file(space, file.path, version: file.modifiedMs) { store.fetching = $0 }
    } catch {
        let words = (error as? Failure).map { $0.reason == "unreachable" ? t("ios.cantReach", store.homeName) : Failure.words($0) }
        let said = UIAlertController(title: file.name, message: words ?? error.localizedDescription, preferredStyle: .alert)
        said.addAction(UIAlertAction(title: t("common.close"), style: .cancel))
        present(said)
        return nil
    }
}

/// Over whatever is on screen: the share sheet and alerts come from menus that are gone by then.
@MainActor
private func present(_ next: UIViewController) {
    let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
    guard var top = scene?.keyWindow?.rootViewController else { return }
    while let above = top.presentedViewController, !above.isBeingDismissed { top = above }
    top.present(next, animated: true)
}

/// A file on its way from home: how much is here, once it takes more than one range.
struct Reading: View {
    let done: Double
    var body: some View {
        Group {
            if done > 0 { ProgressView(value: done).frame(width: 140) } else { ProgressView() }
        }
        .accessibilityLabel(t("common.loading"))
    }
}

/// A row of a list: picture, name, and the quiet meta line.
struct FileRow: View {
    let space: String
    let file: FileItem
    /// Known only by a contact's list, which has no picture of it.
    var listed = false
    /// Whether it leads to the file, not only to what is known of it.
    var opens = true
    var body: some View {
        HStack(spacing: 12) {
            if listed { Glyph(glyph(file)).foregroundStyle(Ink.ink2).frame(width: 44, height: 44) } else { Thumb(space: space, file: file) }
            VStack(alignment: .leading, spacing: 4) {
                Text(file.caption).font(.oTitle).foregroundStyle(Ink.ink).lineLimit(1)
                MetaLine(parts: [file.isPicture ? file.whenText : Dates.when(file.changed), bytes(file.size)])
            }
            Spacer(minLength: 0)
            if opens { Chevron() }
        }
        .padding(.horizontal, 20).padding(.vertical, 8)
        .contentShape(Rectangle())
    }
}

struct FolderRow: View {
    let folder: FileFolder
    var body: some View {
        HStack(spacing: 12) {
            ZStack {
                Ink.sunk
                Glyph("folder", size: 20).foregroundStyle(Ink.ink)
            }
            .frame(width: 44, height: 44).clipShape(RoundedRectangle(cornerRadius: Ink.thumb, style: .continuous))
            VStack(alignment: .leading, spacing: 4) {
                Text(folder.name).font(.oTitle).foregroundStyle(Ink.ink).lineLimit(1)
                MetaLine(parts: [t("ios.items", folder.files)])
            }
            Spacer(minLength: 0)
            Chevron()
        }
        .padding(.horizontal, 20).padding(.vertical, 8)
        .contentShape(Rectangle())
    }
}

/// Rows on the paper, divided by hairlines that start where the text starts.
struct CardList<Item: Identifiable, Row: View>: View {
    let items: [Item]
    var inset: CGFloat = 76
    @ViewBuilder let row: (Item) -> Row
    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.element.id) { i, item in
                row(item)
                if i < items.count - 1 { Hairline(color: Ink.line2).padding(.leading, inset) }
            }
        }
    }
}

struct InfoRows: View {
    let rows: [(String, String)]
    var body: some View {
        let shown = rows.filter { !$0.1.isEmpty }
        VStack(spacing: 0) {
            ForEach(Array(shown.enumerated()), id: \.offset) { i, row in
                HStack(alignment: .firstTextBaseline, spacing: 16) {
                    Text(row.0).font(.oSub).foregroundStyle(Ink.ink2)
                    Spacer(minLength: 12)
                    Text(row.1).font(.oSub).foregroundStyle(Ink.ink).multilineTextAlignment(.trailing).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 16).padding(.vertical, 12)
                .accessibilityElement(children: .combine)
                if i < shown.count - 1 { Hairline(color: Ink.line2).padding(.leading, 16) }
            }
        }
        .inkCard()
        .padding(.horizontal, 20)
    }
}

/// When, where, who: the facts behind an item, on a sheet.
struct InfoSheet: View {
    let title: String
    let rows: [(String, String)]
    var notes: [String] = []
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    InfoRows(rows: rows)
                    ForEach(notes, id: \.self) { Sentence($0) }.font(.oSmall).padding(.horizontal, 36)
                }
                .padding(.vertical, 12)
            }
            .background(Ink.paper)
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { CloseButton() } }
        }
        .presentationDetents([.medium, .large])
    }

    static func file(_ space: String, _ file: FileItem, _ store: Store) -> InfoSheet {
        let collection = store.collection(space)
        let owner = collection?.shared == true ? collection?.fromName : nil
        return InfoSheet(title: file.name, rows: [
            (t("ios.info.title"), file.givenTitle ?? ""),
            (t("collections.taken"), file.taken.map(Dates.readable) ?? ""),
            (t("collections.colPlace"), file.place ?? ""),
            (t("ios.info.edited"), file.changed.formatted(date: .abbreviated, time: .shortened)),
            (t("collections.colSize"), bytes(file.size)),
            (t("ios.info.collection"), store.title(of: space)),
            (t("collections.factStored"), collection.map(store.place(of:)) ?? ""),
            (t("ios.info.path"), file.path),
        ], notes: [file.credit, owner.map { t("ios.originalStays", $0) }].compactMap { $0 })
    }
}

/// Who did something, as a ring: a person's initial, or the glyph of an agent, plugin or device.
struct Avatar: View {
    let item: AccessItem
    var body: some View {
        ZStack {
            Circle().strokeBorder(Ink.ink, lineWidth: 1).background(Circle().fill(Ink.raised))
            switch item.who {
            case "person": Text(String((item.name ?? "?").prefix(1)).uppercased()).font(.oInitial)
            case "assistant": Glyph("ai", size: 16)
            case "plugin": Glyph("grid", size: 16)
            case "device": Image(systemName: "iphone").font(.system(size: 15))
            case "you": Glyph("computer", size: 16)
            default: Text("?").font(.oInitial)
            }
        }
        .foregroundStyle(Ink.ink)
        .frame(width: 32, height: 32)
        .accessibilityHidden(true)
    }
}

struct ActivityRow: View {
    let item: AccessItem
    @Environment(Store.self) private var store
    var body: some View {
        // How many times, as the computer's Activity counts: not for a device, whose every screen is many requests.
        let times = item.count > 1 && item.who != "device" && !["assistant_read", "assistant_organize"].contains(item.method)
        HStack(spacing: 12) {
            Avatar(item: item)
            VStack(alignment: .leading, spacing: 4) {
                Text(Activity.sentence(item, own: store.device?.did) + (times ? " ×\(item.count)" : ""))
                    .font(.oSub).foregroundStyle(item.outcome == "allowed" ? Ink.ink : Ink.signal)
                    .fixedSize(horizontal: false, vertical: true)
                MetaLine(parts: [item.at.formatted(date: .omitted, time: .shortened)])
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 20).padding(.vertical, 12)
        .contentShape(Rectangle())
    }
}

enum CSV {
    static func parse(_ text: String, separator: Character = ",") -> [[String]] {
        var rows: [[String]] = [], row: [String] = [], field = "", quoted = false
        var chars = Array(text)[...]
        while let c = chars.popFirst() {
            if quoted {
                if c == "\"" {
                    if chars.first == "\"" { field.append("\""); chars.removeFirst() } else { quoted = false }
                } else { field.append(c) }
            } else if c == "\"" { quoted = true
            } else if c == separator { row.append(field); field = ""
            } else if c == "\n" || c == "\r" || c == "\r\n" {
                row.append(field); rows.append(row); row = []; field = ""
            } else { field.append(c) }
        }
        if !field.isEmpty || !row.isEmpty { row.append(field); rows.append(row) }
        return rows
    }
}
