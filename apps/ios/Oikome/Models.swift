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

import Foundation

// The data center's answers, as `packages/api` types them; only the fields these screens use.

struct PhoneStatus: Decodable, Equatable {
    var paired: Bool
    var debug: Bool
    var homeName: String
    var deviceName: String
    var appVersion: String
    var homeVersion: String
    /// `home`, `away`, `offline`, `removed`, `incompatible` or `unpaired`.
    var state: String
    var reason: String

    static let unpaired = PhoneStatus(paired: false, debug: false, homeName: "", deviceName: "iPhone", appVersion: "",
                                      homeVersion: "", state: "unpaired", reason: "")
    var connected: Bool { state == "home" || state == "away" }
    /// Why it is not connected, in words.
    var why: String { Failure.words(Failure(code: "", message: "", reason: reason)) }
}

struct NodeInfo: Decodable {
    var name: String
    var version: String
    var host: String
    var homeCards: [HomeCard]?
    /// The data center's name as the apps show it: the name the owner gave it, else its computer's.
    var title: String { name.isEmpty ? host : name }
}

struct HomeCard: Decodable, Hashable, Identifiable {
    var id: String
    var chart: HomeChart?
    var pin: HomePin?
}

struct HomeChart: Decodable, Hashable {
    var space: String
    var table: String
    var name: String
    /// What it draws, as JSON (`ChartShape`).
    var config: String
}

struct HomePin: Decodable, Hashable {
    var space: String
    var path: String?
    /// `collection`, `folder` or `file`.
    var kind: String
    var name: String
}

struct InPlace: Decodable, Hashable {
    var place: String?
    var path: String
    var files: Int
    var reachable: Bool?
}

struct SpaceSummary: Decodable, Hashable, Identifiable {
    var name: String
    /// `analytical`, `transactional` or `remote` (shared with this data center).
    var kind: String
    var storage: String?
    var fromName: String?
    var expiresAt: Double?
    var inPlace: InPlace?
    var sizeBytes: Double?
    var changedAtMs: Double?
    var id: String { name }
    var shared: Bool { kind == "remote" }
    /// What the computer's screens call it (`collectionTitle` in `packages/screens/src/covers.tsx`): a folder viewed in
    /// place under the name made from its own goes by the folder's, in whatever script it is written; a second folder
    /// of that name keeps its number.
    var title: String {
        guard let folder = inPlace?.path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) else { return name }
        let slug = folder.lowercased().replacing(/[^a-z0-9]+/, with: "-").trimmingCharacters(in: ["-"])
        let made = slug.isEmpty ? "folder" : slug.first!.isLetter ? slug : "folder-" + slug
        if name == made { return folder }
        guard name.hasPrefix(made + "-") else { return name }
        let number = name.dropFirst(made.count + 1)
        return !number.isEmpty && number.allSatisfy(\.isNumber) ? "\(folder)-\(number)" : name
    }
}

struct FileFolder: Decodable, Hashable, Identifiable {
    var name: String
    var files: Int
    var modifiedMs: Double?
    var photos: Int
    var notes: Int
    var cover: [FileItem]
    var id: String { name }
}

struct FileItem: Decodable, Hashable, Identifiable {
    var path: String
    var name: String
    /// `image`, `note`, `table`, `dataset` or `other`.
    var kind: String
    var size: Double
    var modified: String
    var modifiedMs: Double
    var title: String?
    var taken: String?
    var written: String?
    var place: String?
    var credit: String?
    var text: String?
    var thumbnail: Bool
    var preview: String?
    var content: FileContent
    var id: String { path }
    /// The title someone gave it: home calls a file without one by its name.
    var givenTitle: String? { title == (name as NSString).deletingPathExtension ? nil : title }
    /// What a card or a row calls it: a note or a picture by its title, any other file by its name, as its own page does.
    var caption: String { kind == "note" ? title ?? name : isPicture ? givenTitle ?? name : name }
    /// How it opens: `read`, `source`, `table`, `image`, `audio`, `video` or `pdf`, the first the data center offers.
    var view: String? { content.views.first }
    var ext: String { (name as NSString).pathExtension.lowercased() }
    var folder: String { (path as NSString).deletingLastPathComponent }
    /// Shown as a picture: an image iOS decodes (not SVG), or a file a plugin makes a picture of (a RAW file's stored one).
    var isPicture: Bool { (content.views.contains("image") && content.format != "svg") || preview != nil }
    /// Whether home has a thumbnail of it: one its index made, or one of its preview.
    var hasThumb: Bool { (kind == "image" && thumbnail) || preview != nil }
    /// Whether its face is its own words or rows, as home's index keeps them.
    var hasText: Bool { kind != "dataset" && ["read", "source", "table"].contains(view) && !(text ?? "").isEmpty }
    /// Whether it is a workbook, as home tells one (`EXTENSIONS` in `crates/oikome-connect/src/sheets.rs`).
    var isWorkbook: Bool { ["xlsx", "xlsm", "xls", "xlsb", "ods"].contains(ext) }
    /// Whether this iPhone can make a picture of it once it is read from home: a small file that home has no
    /// thumbnail of and that iOS draws itself (a PDF's first page, a document, a workbook, a drawing).
    var madeFace: Bool { !hasThumb && !hasText && size <= Self.madeLimit && Self.made.contains(ext) }
    /// Whether its face is a picture: home's thumbnail, or one made here.
    var hasPicture: Bool { hasThumb || madeFace }
    /// Whether its face shows what is in it, not only which kind it is.
    var hasFace: Bool { hasPicture || hasText }
    var changed: Date { Date(timeIntervalSince1970: modifiedMs / 1000) }
    /// When it was taken or written, else changed, as the computer's covers order files (`fileItems` in
    /// `packages/screens/src/content.ts`).
    var when: Date { Dates.date((kind == "image" ? taken : written) ?? "") ?? changed }
    /// When it was taken, a day without a time; else when it changed.
    var whenText: String { Dates.date(taken ?? "").map(Dates.dated) ?? Dates.when(changed) }
}

extension FileItem {
    /// The kinds Quick Look draws from the file alone, and SVG, which a page draws: Quick Look makes a picture of its source.
    private static let made: Set<String> = ["svg", "pdf", "xlsx", "xls", "docx", "doc", "pptx", "ppt", "numbers", "pages", "key", "rtf"]
    /// A face is not worth a long read: half of the most home sends at once.
    private static let madeLimit: Double = 4 * 1024 * 1024
}

struct FileContent: Decodable, Hashable {
    var format: String
    var views: [String]
}

struct FileListing: Decodable {
    var folders: [FileFolder]
    var files: [FileItem]
    var total: Int
}

struct Storage: Decodable, Hashable, Identifiable {
    var name: String?
    var label: String
    var type: String
    var freeBytes: Double?
    var totalBytes: Double?
    var id: String { name ?? "" }
    /// So little is left that the owner has to see to it, by the computer's own rule (`packages/screens/src/status.ts`).
    var nearlyFull: Bool {
        guard let free = freeBytes, let total = totalBytes, total > 0 else { return false }
        return free / total < 0.05 || free < 5_000_000_000
    }
}

struct Source: Decodable, Hashable, Identifiable {
    var name: String
    var space: String
    var kind: String
    var pulledAtMs: Double?
    var failedAtMs: Double?
    var failure: String?
    var id: String { name }
    /// Its last read failed, and none has worked since.
    var stopped: Bool { (failedAtMs ?? 0) > (pulledAtMs ?? 0) }
}

struct AccessItem: Decodable, Hashable, Identifiable {
    var id: Int
    var atMs: Double
    var did: String?
    /// `you`, `device`, `person`, `plugin`, `assistant` or `unknown`.
    var who: String
    var name: String?
    var method: String
    var spaces: [String]
    /// `allowed`, `denied` or `failed`.
    var outcome: String
    var reason: String?
    var count: Int
    var detail: String?
    var at: Date { Date(timeIntervalSince1970: atMs / 1000) }
}

struct Device: Decodable {
    var did: String
    var name: String
    var addedAtMs: Double
}

struct Share: Decodable, Hashable, Identifiable {
    var id: String
    var space: String
    var did: String
    var contactName: String?
    var expiresAt: Double
    var status: String
}

struct SearchHit: Decodable, Hashable, Identifiable {
    var collection: String
    var table: String
    var key: [String]?
    var column: String
    var excerpt: String
    var id: String { [collection, table, column, excerpt, (key ?? []).joined(separator: "/")].joined(separator: "\u{1}") }
    /// The excerpt from a whole word on: home cuts it by its length.
    var words: String {
        guard excerpt.hasPrefix("…"), let cut = excerpt.prefix(16).firstIndex(where: \.isWhitespace) else { return excerpt }
        return "…" + excerpt[excerpt.index(after: cut)...]
    }
}

struct SearchResults: Decodable { var hits: [SearchHit] }

extension [FileItem] {
    /// The three files a cover of files shows: those that show what is in them before those that only say their kind.
    var faces: [FileItem] {
        let shown = filter { $0.hasFace || $0.isWorkbook }
        return Array((shown + filter { !($0.hasFace || $0.isWorkbook) }).prefix(3))
    }
}

/// The tables home made of a collection's data files, as `file_analysis` lists them.
struct FileAnalysis: Decodable { var tables: [Sheet] }

/// A table made of a data file: the rows of one sheet of a workbook, say.
struct Sheet: Decodable, Hashable {
    var name: String
    var files: [String]
    var sheet: String?
    var problem: String?
}

struct TableSummary: Decodable, Hashable, Identifiable {
    var name: String
    var rows: Int?
    var key: [String]
    var id: String { name }
}

/// Rows of a table, as the Rust core passes them: column names and types, each cell as text.
struct Rows: Decodable {
    struct Column: Decodable, Hashable { var name: String; var type: String }
    var columns: [Column]
    var rows: [[String?]]

    /// The rows as a table's face draws them: the names of the columns a reader reads, then each row's cells.
    var face: [[String]] {
        let read = columns.indices.filter { !columns[$0].name.hasPrefix("_") }
        return [read.map { columns[$0].name }] + rows.map { row in read.map { $0 < row.count ? row[$0] ?? "" : "" } }
    }

    /// The columns that say when and what, when these rows are notes kept as rows (flomo's memos, say). Told as the
    /// computer tells notes (`shapeOf` in `packages/screens/src/content.ts`): a few columns, one of them text people
    /// wrote, long on average. What a reader does not read is left out of the count first: hidden columns, the key,
    /// and a column that repeats another as HTML.
    func memo(key: [String]) -> (text: Int, when: Int?)? {
        guard !rows.isEmpty else { return nil }
        let names = Set(columns.map(\.name))
        let read = columns.indices.filter { c in
            let name = columns[c].name
            return !name.hasPrefix("_") && !key.contains(name)
                && !(name.hasSuffix("_html") && names.contains(String(name.dropLast(5))))
        }
        guard read.count <= 3 else { return nil }
        let cells: (Int) -> [String] = { c in rows.map { c < $0.count ? $0[c] ?? "" : "" } }
        let when = read.first { c in
            let type = columns[c].type.lowercased()
            if type.contains("date") || type.contains("timestamp") { return true }
            let said = cells(c).filter { !$0.isEmpty }
            return !said.isEmpty && said.allSatisfy { $0.first?.isNumber == true && Dates.date($0) != nil }
        }
        guard let text = read.first(where: { c in
            c != when && columns[c].type.lowercased().contains("utf8") && cells(c).reduce(0) { $0 + $1.count } / rows.count >= 40
        }) else { return nil }
        return (text, when)
    }
}

/// A file of a folder a contact shares, as the contact's `files` table says it
/// (`crates/oikome-node/src/file_object.rs`), and the table its rows are read from when it is one.
struct SharedFile: Identifiable {
    var file: FileItem
    var table: String?
    var id: String { file.path }
}

extension Rows {
    /// The files these rows list; none when they are not of a `files` table.
    var sharedFiles: [SharedFile] {
        struct Facts: Decodable { var title, taken, written, place, credit, table: String?; var tables: [String]? }
        let at = Dictionary(columns.enumerated().map { ($1.name, $0) }, uniquingKeysWith: { first, _ in first })
        return rows.compactMap { row in
            func cell(_ name: String) -> String? { at[name].flatMap { $0 < row.count ? row[$0] : nil } }
            guard let path = cell("path"), let name = cell("name"), let metadata = cell("metadata"),
                  let facts = try? JSONDecoder().decode(Facts.self, from: Data(metadata.utf8)) else { return nil }
            let format = cell("format") ?? "", text = cell("text")
            let view: String? = if cell("kind") == "table" { "table" }
                else if glyph(extension: format) == "photo" { "image" }
                else if ["md", "markdown"].contains(format) { "read" }
                else if text != nil { "source" }
                else { nil }
            let kind = switch view { case "table": "table"; case "image": "image"; case "read", "source": "note"; default: "other" }
            let changed = cell("modified").flatMap(Dates.utc)?.timeIntervalSince1970 ?? 0
            return SharedFile(
                file: FileItem(path: path, name: name, kind: kind, size: cell("size").flatMap(Double.init) ?? 0, modified: "", modifiedMs: changed * 1000,
                               title: facts.title, taken: facts.taken, written: facts.written, place: facts.place, credit: facts.credit, text: text,
                               thumbnail: false, content: FileContent(format: format, views: view.map { [$0] } ?? [])),
                table: facts.table ?? facts.tables?.first)
        }
    }
}

// Requests.

struct ListFiles: Encodable {
    var space: String
    var folder: String?
    var offset: Int?
    var limit: Int?
    var deep: Bool?
    var kind: String?
    /// `name`, `modified`, `size` or `kind`.
    var sort: String?
    var descending: Bool?
    var takenOn: [String]?
}

struct FileRef: Encodable, Hashable {
    var space: String
    var path: String
}

struct ReadRows: Encodable {
    var space: String
    var table: String
    var limit: Int?
    var offset: Int?
}

struct ReadFileRows: Encodable {
    var space: String
    var path: String
    var limit: Int?
    var offset: Int?
}

struct SpaceRef: Encodable { var space: String }

enum Dates {
    private static let iso: DateFormatter = {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyy-MM-dd"; return f
    }()
    static func date(_ s: String) -> Date? { s.count >= 10 ? iso.date(from: String(s.prefix(10))) : nil }
    /// A moment as a table writes one: UTC, without saying so.
    static func utc(_ s: String) -> Date? {
        try? Date.ISO8601FormatStyle(includingFractionalSeconds: s.contains(".")).parse(s + "Z")
    }
    /// A day as this iPhone writes it: "Dec 4, 2025".
    static func readable(_ s: String) -> String { date(s).map { $0.formatted(date: .abbreviated, time: .omitted) } ?? s }
    /// When something happened, the way lists say it: today's time, else the day, with its year when not this one.
    static func when(_ date: Date) -> String {
        Calendar.current.isDateInToday(date) ? date.formatted(date: .omitted, time: .shortened) : dated(date)
    }
    static func day(_ date: Date) -> String { date.formatted(.dateTime.month(.abbreviated).day()) }
    /// A day in a list that runs over years: this year's without its year.
    static func dated(_ date: Date) -> String {
        Calendar.current.isDate(date, equalTo: Date(), toGranularity: .year) ? day(date) : date.formatted(date: .abbreviated, time: .omitted)
    }
    /// A moment in full: today's by its time alone.
    static func moment(_ date: Date) -> String {
        date.formatted(date: Calendar.current.isDateInToday(date) ? .omitted : .abbreviated, time: .shortened)
    }
}

/// A column's header as the computer writes it (`columnLabel` in `packages/screens/src/format.ts`): "created_at" reads
/// "Created at", "user_id" "User ID", "room_celsius" "Room (°C)".
func columnLabel(_ name: String) -> String {
    let units = ["celsius": "°C", "fahrenheit": "°F", "pct": "%", "percent": "%", "kwh": "kWh", "km": "km", "kg": "kg"]
    func words(_ name: String) -> String {
        let text = name.split(whereSeparator: { $0 == "_" || $0 == "-" || $0.isWhitespace })
            .map { ["id", "url", "uuid", "ip", "api"].contains($0.lowercased()) ? $0.uppercased() : String($0) }
            .joined(separator: " ")
        return text.isEmpty ? name : text.prefix(1).uppercased() + text.dropFirst()
    }
    if let cut = name.lastIndex(where: { $0 == "_" || $0 == "-" }), cut > name.startIndex,
       let unit = units[name[name.index(after: cut)...].lowercased()] {
        return "\(words(String(name[..<cut]))) (\(unit))"
    }
    return words(name)
}

/// A size as this iPhone writes it: "1.2 GB".
/// A size as the computer says it: "3.1 kB", "413 GB".
func bytes(_ count: Double) -> String {
    let units: [UnitInformationStorage] = [.bytes, .kilobytes, .megabytes, .gigabytes, .terabytes]
    var value = count, unit = 0
    while value >= 1000, unit < units.count - 1 { value /= 1000; unit += 1 }
    return Measurement(value: value, unit: units[unit])
        .formatted(.measurement(width: .abbreviated, usage: .asProvided, numberFormatStyle: .number.precision(.fractionLength(0...(value < 100 ? 1 : 0)))))
}

/// Room used of the whole as the computer's sidebar says it: "1.2 / 1.8 TB", "512 GB / 1.8 TB" when the units differ.
func usedOfTotal(_ used: Double, _ total: Double) -> String {
    let (used, total) = (bytes(used), bytes(total))
    let unit = { (text: String) in text.drop { $0.isNumber || $0.isWhitespace || ".,".contains($0) } }
    return (unit(used) == unit(total) ? used.dropLast(unit(used).count).trimmingCharacters(in: .whitespaces) : used) + " / " + total
}
