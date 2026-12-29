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

/// What a collection reads as and the files that show it, chosen as the computer's covers choose (`loadPreview` and
/// `folderPreview` in `packages/screens/src/content.ts`), so this iPhone and the computer say the same of a collection.
struct Preview {
    enum Kind { case photos, notes, files, memos, table, empty }

    var kind = Kind.empty
    /// How many it holds of its kind; every file when `mixed`.
    var count: Int?
    /// Photos or notes are not most of what it holds: it is a folder of files, and counted as one.
    var mixed = false
    /// What its cover shows: the newest pictures of a collection of photos, else its first files.
    var cover: [FileItem] = []
    /// The newest of what it reads as, the newest first, for Home.
    var recent: [FileItem] = []
    /// The first rows of a collection kept as a table, and which of their columns say when and what when they are notes.
    var rows: Rows?
    var memo: (text: Int, when: Int?)?

    /// "15 photos", "19 files", "6 notes", "3 rows": the computer's words for how much a collection holds.
    var words: String {
        guard let count else { return "" }
        switch kind {
        case .empty: return ""
        case .photos where !mixed: return t("collections.count", count, "photos")
        case .notes where !mixed: return t("collections.count", count, "notes")
        case .memos: return t("collections.count", count, "notes")
        case .table: return t("collections.count", count, "table")
        default: return t("collections.folderFiles", count)
        }
    }

    private static let listed = 12

    /// Nil when home could not be asked.
    static func read(_ space: SpaceSummary) async -> Preview? {
        if space.inPlace != nil && !space.shared { return await folder(space.name) }
        guard let tables = try? await Core.call("list_tables", SpaceRef(space: space.name), as: [TableSummary].self) else { return nil }
        // A collection made by Save To keeps its files and lists them as a folder does.
        if tables.contains(where: { $0.name == "_oikome_files" }) { return await folder(space.name) }
        // A folder a contact shares is known by its files, not by the tables made of them.
        if space.shared, let list = tables.first(where: { $0.name == "files" }),
           let files = try? await Core.call("read_rows", ReadRows(space: space.name, table: list.name, limit: listed), as: Rows.self).sharedFiles, !files.isEmpty {
            // What people named before the tables: a folder of photos keeps its captions in one.
            return Preview(kind: .files, count: list.rows, mixed: true, cover: (files.filter { $0.table == nil } + files.filter { $0.table != nil }).map(\.file))
        }
        guard let table = tables.first(where: { !$0.name.hasPrefix("_") }), table.rows != 0 else { return Preview() }
        guard let rows = try? await Core.call("read_rows", ReadRows(space: space.name, table: table.name, limit: listed), as: Rows.self)
        else { return nil }
        let memo = rows.memo(key: table.key)
        return Preview(kind: memo == nil ? .table : .memos, count: table.rows, rows: rows, memo: memo)
    }

    /// A folder: the newest photos it holds itself, else its own notes; only when it holds neither, those of its
    /// folders; else its files, whatever they are.
    private static func folder(_ space: String) async -> Preview? {
        @Sendable func list(_ kind: String?, deep: Bool) async -> FileListing? {
            try? await listing(ListFiles(space: space, limit: listed, deep: deep ? true : nil, kind: kind,
                                         sort: deep ? nil : "modified", descending: deep ? nil : true))
        }
        async let ownPhotos = list("image", deep: false), ownNotes = list("note", deep: false)
        async let allPhotos = list("image", deep: true), allNotes = list("note", deep: true)
        async let everything = list(nil, deep: true)
        // Its first files as it lists them, for a cover of files: those that show what is in them before the rest.
        async let first = try? listing(ListFiles(space: space, limit: 8))
        guard let all = await everything, let photos = await allPhotos, let notes = await allNotes else { return nil }
        let newest: ([FileItem]) -> [FileItem] = { $0.sorted { $0.when > $1.when } }
        let faces = (await first?.files ?? []).faces
        let choices: [(shown: FileListing?, ofKind: FileListing, kind: Kind)] = [
            (await ownPhotos, photos, .photos), (await ownNotes, notes, .notes), (photos, photos, .photos), (notes, notes, .notes),
        ]
        for choice in choices {
            guard let shown = choice.shown, !shown.files.isEmpty else { continue }
            // Counted in all its folders. Where they are not most of what it holds, it is a folder of files.
            let mixed = choice.ofKind.total * 2 <= all.total
            return Preview(kind: choice.kind, count: mixed ? all.total : choice.ofKind.total, mixed: mixed,
                           cover: choice.kind == .photos ? newest(shown.files) : faces.isEmpty ? shown.files : faces,
                           recent: newest(choice.ofKind.files))
        }
        return Preview(kind: all.files.isEmpty ? .empty : .files, count: all.total, mixed: true,
                       cover: faces.isEmpty ? all.files : faces, recent: newest(all.files))
    }
}
