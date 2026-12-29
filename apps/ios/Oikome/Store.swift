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

import QuickLookThumbnailing
import SwiftUI

enum AppTab: Hashable { case home, collections, discover, search }

/// Where a tap goes. Files are named by their collection and their path in it.
enum Route: Hashable {
    case collection(String)
    case folder(String, String)
    case photo(String, String)
    case note(String, String)
    /// A note a contact shares, read with the list of their files: home has no such file to open.
    case sharedNote(String, FileItem)
    case fileTable(String, String)
    case table(String, String)
    case pdf(String, String)
    case preview(String, String)
    /// A file known by its path alone (a pin, a search hit): opened once home says what it is.
    case file(String, String)
    case card(String)
    case activity

    /// Whether its page takes the whole screen, the bar at the foot of the others gone.
    var fillsScreen: Bool {
        switch self {
        case .collection, .folder, .activity: false
        default: true
        }
    }
}

/// What this iPhone knows of the data center at home, read through the Rust core, and where each tab is.
@Observable @MainActor
final class Store {
    var status = PhoneStatus.unpaired
    var started = false
    var info: NodeInfo?
    var collections: [SpaceSummary] = []
    var storages: [Storage] = []
    var sources: [Source] = []
    var access: [AccessItem] = []
    var device: Device?
    /// What each collection reads as, by its name, once read.
    var previews: [String: Preview] = [:]
    private var reading: [String: (version: Double, task: Task<Preview?, Never>)] = [:]
    /// The tables made of each collection's data files, by file, and the first rows of those shown as faces.
    private var analyses: [String: Task<[Sheet], Never>] = [:]
    private var tableFaces: [String: Rows] = [:]
    /// When everything above was last read whole.
    var syncedAt: Date?
    /// Something could not be read, home being out of reach.
    private var behind = false
    var failure: Failure?

    var tab: AppTab = .home {
        didSet {
            guard tab == .search, oldValue != .search else { return }
            beforeSearch = oldValue
            // Results left open keep the range they were found in.
            if query.isEmpty { searchIn = searched(on: oldValue) }
        }
    }
    /// The tab search was opened from, where leaving it goes back to.
    private var beforeSearch: AppTab = .home
    /// The pages open over each tab's first one.
    var paths: [AppTab: [Route]] = [:]
    var showComputer = false
    var showSettings = false
    var query = ""
    /// The one collection a search looks in; every one of the owner's without it.
    var searchIn: String?
    /// How much of a file has been read from home for the share sheet or the pasteboard, while it is.
    var fetching: Double?

    var mine: [SpaceSummary] { collections.filter { !$0.shared } }
    var sharedWithYou: [SpaceSummary] { collections.filter(\.shared) }
    /// Where the owner's collections are kept, each place once.
    var places: [String] { mine.map(place(of:)).reduce(into: []) { if !$0.contains($1) { $0.append($1) } } }
    /// As the computer's screens name it: "My data center" until the owner names it.
    var homeName: String {
        let name = info?.title ?? status.homeName
        return name.isEmpty ? t("defaultName") : name
    }

    /// How this iPhone stands with home, in a word.
    var stateWords: String { status.connected ? t("ios.connected") : t("mobile.states.\(status.state)") }

    func start() async {
        Core.heard = heard
        Originals.clear()
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let web = Bundle.main.resourceURL!.appendingPathComponent("web")
        do {
            let reply = try await Core.invoke("start", ["dataDir": support.path, "resourcesDir": web.path])
            status = try JSONDecoder().decode(PhoneStatus.self, from: reply.body)
        } catch let failure as Failure {
            self.failure = failure
        } catch {}
        started = true
        if status.paired { await refresh() }
    }

    /// Read everything Home and the lists show, side by side; what fails keeps what was read before.
    func refresh() async {
        behind = false
        analyses = [:]; tableFaces = [:]
        async let info = try? Core.call("node_info", as: NodeInfo.self)
        async let collections = try? Core.call("list_spaces", as: [SpaceSummary].self)
        async let storages = try? Core.call("list_storages", as: [Storage].self)
        async let sources = try? Core.call("list_sources", as: [Source].self)
        async let access = today()
        async let device = try? Core.call("this_device", as: Device.self)
        let read = await (info, collections, storages, sources, access, device)
        if let value = read.0 { self.info = value }
        if let value = read.1 { self.collections = value.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending } }
        if let value = read.2 { self.storages = value }
        if let value = read.3 { self.sources = value }
        if let value = read.4 { self.access = value }
        if let value = read.5 { self.device = value }
        if read.0 != nil && read.1 != nil { syncedAt = Date() } else { behind = true }
        await readStatus()
    }

    /// Where a call home went otherwise than the app says home stands, the core, which notes each call, is asked; and what
    /// could not be read before is read once home answers again.
    private func heard(_ answered: Bool) {
        guard status.paired, answered != status.connected else { return }
        Task {
            await readStatus()
            if !status.connected { behind = true } else if behind { await refresh() }
        }
    }

    /// Activity back to the start of today, so that who else looked today is whole: this iPhone's own reads are
    /// lines of it too.
    /// shortcut: at most four pages of 500 lines, ask home for others' lines alone if a day ever holds more.
    private func today() async -> [AccessItem]? {
        struct Page: Encodable {
            let limit: Int
            let beforeId: Int?
        }
        let midnight = Calendar.current.startOfDay(for: Date())
        var lines: [AccessItem] = []
        for _ in 0..<4 {
            guard let page = try? await Core.call("list_access", Page(limit: 500, beforeId: lines.last?.id), as: [AccessItem].self)
            else { return lines.isEmpty ? nil : lines }
            lines += page
            if page.count < 500 || lines.last.map({ $0.at < midnight }) ?? true { break }
        }
        return lines
    }

    func readStatus() async {
        if let reply = try? await Core.invoke("phone_status", Empty()),
           let read = try? JSONDecoder().decode(PhoneStatus.self, from: reply.body) {
            status = read
        }
    }

    /// The data center a pairing QR names, before pairing with it.
    func inspect(_ qr: String) async throws -> String {
        let reply = try await Core.invoke("inspect_pairing", ["qr": qr])
        return try JSONDecoder().decode(String.self, from: reply.body)
    }

    func pair(_ qr: String) async throws {
        _ = try await Core.invoke("pair", ["qr": qr])
        await readStatus()
        await refresh()
    }

    /// Revoke this iPhone at home; when home can't be reached, forget it here only.
    func disconnect() async throws {
        _ = try await Core.invoke("disconnect", Empty())
        reset()
    }

    func forget() async throws {
        _ = try await Core.invoke("forget_home", Empty())
        reset()
    }

    private func reset() {
        status = .unpaired
        info = nil; collections = []; storages = []; sources = []; access = []; device = nil; syncedAt = nil
        previews = [:]; reading = [:]; analyses = [:]; tableFaces = [:]
        paths = [:]; tab = .home; showComputer = false; showSettings = false; query = ""
        UserDefaults.standard.removeObject(forKey: SearchView.recentKey)
        Thumbs.shared.clear()
        Originals.clear()
    }

    func collection(_ name: String) -> SpaceSummary? { collections.first { $0.name == name } }

    /// What a collection is called, for a file, hit or pin that has only its name.
    func title(of space: String) -> String { collection(space)?.title ?? space }

    /// Where a collection is kept, as Collections names it: a folder viewed in place is where the folder is.
    func place(of space: SpaceSummary) -> String {
        if space.shared { return space.fromName ?? "" }
        let place: String? = if let folder = space.inPlace { folder.place } else { space.storage }
        return storages.first { $0.name == place }.map(title(of:)) ?? place ?? homeName
    }

    /// What a place is called here. The computer calls its own disk Local; from this iPhone that disk is the
    /// computer's, so it goes by the data center's name.
    func title(of storage: Storage) -> String { storage.name == nil ? homeName : storage.label }

    /// What `space` reads as, read once for each state of it and shared by every cover, tile and Home. A read that
    /// fails keeps what was read before and is tried again next time.
    @discardableResult
    func preview(of space: SpaceSummary) async -> Preview {
        let version = space.changedAtMs ?? 0
        if let known = reading[space.name], known.version == version {
            return await known.task.value ?? previews[space.name] ?? Preview()
        }
        let task = Task { await Preview.read(space) }
        reading[space.name] = (version, task)
        if let found = await task.value {
            previews[space.name] = found
        } else if reading[space.name]?.version == version {
            reading[space.name] = nil
        }
        return previews[space.name] ?? Preview()
    }

    /// The tables home made of a collection's data files. Read once, until the next refresh.
    func madeTables(_ space: String) async -> [Sheet] {
        let read = analyses[space] ?? Task {
            ((try? await Core.call("file_analysis", SpaceRef(space: space), as: FileAnalysis.self))?.tables ?? []).filter { $0.problem == nil }
        }
        analyses[space] = read
        return await read.value
    }

    /// Those made of the sheets of the workbook at `path`, which its rows are read from: none when the owner has made
    /// none of it.
    func sheets(_ space: String, _ path: String) async -> [Sheet] {
        await madeTables(space).filter { $0.files == [path] }
    }

    /// The first rows of a workbook's first sheet, for its face.
    func rows(ofWorkbook path: String, in space: String) async -> Rows? {
        guard let sheet = await sheets(space, path).first else { return nil }
        let key = "table:" + space + "/" + sheet.name
        if let hit = tableFaces[key] { return hit }
        let rows = try? await Core.call("read_rows", ReadRows(space: space, table: sheet.name, limit: 8), as: Rows.self)
        tableFaces[key] = rows
        return rows
    }

    /// The first rows of a table file, for its face: the index keeps only its first lines. A file home cannot read
    /// as rows is asked once, not each time its face comes into view.
    func rows(ofTable path: String, in space: String) async -> Rows? {
        let key = "file:" + space + "/" + path
        if let hit = tableFaces[key] { return hit }
        let rows = (try? await Core.call("read_file_rows", ReadFileRows(space: space, path: path, limit: 8), as: Rows.self))
            ?? Rows(columns: [], rows: [])
        tableFaces[key] = rows
        return rows
    }

    /// What others did, the newest first: the owner and their own devices are not news.
    var others: [AccessItem] { access.filter { ["person", "assistant", "plugin"].contains($0.who) } }

    func leaveSearch() {
        query = ""
        tab = beforeSearch
    }

    /// The collection open on `tab`, if home searches it: a contact's is searched on their own computer.
    private func searched(on tab: AppTab) -> String? {
        switch paths[tab]?.last {
        case .collection(let space), .folder(let space, _): mine.contains { $0.name == space } ? space : nil
        default: nil
        }
    }

    /// Every collection, whatever was open on that tab.
    func showCollections() {
        paths[.collections] = []
        tab = .collections
    }

    /// Open a collection's folder or file from anywhere: the Collections tab, at that place.
    func show(_ space: String, folder: String?) {
        tab = .collections
        var path: [Route] = [.collection(space)]
        if let folder, !folder.isEmpty { path.append(.folder(space, folder)) }
        paths[.collections] = path
    }
}

/// A folder's files, as the data center lists them.
func listing(_ request: ListFiles) async throws -> FileListing {
    try await Core.call("list_files", request)
}

/// Pictures of files, from the data center: its 512px thumbnails, kept while the app runs.
@MainActor
final class Thumbs {
    static let shared = Thumbs()
    private let cache = NSCache<NSString, UIImage>()

    func clear() { cache.removeAllObjects() }

    func cached(_ space: String, _ path: String) -> UIImage? { cache.object(forKey: "\(space)/\(path)" as NSString) }

    /// Read the pictures of a page of files before laying it out, so each keeps its shape.
    func preload(_ space: String, _ files: [FileItem]) async {
        await withTaskGroup(of: Void.self) { group in
            // A workbook shows its rows where home made a table of it, so its picture is made only when asked for.
            for file in files where file.hasPicture && !file.isWorkbook && cached(space, file.path) == nil {
                group.addTask { _ = await self.image(space, file) }
            }
        }
    }

    /// A file's picture: home's thumbnail, else the one iOS makes of the file itself; nil for a file with neither.
    func image(_ space: String, _ file: FileItem) async -> UIImage? {
        if file.hasThumb { return await image(space, file.path) }
        guard file.madeFace else { return nil }
        let key = "\(space)/\(file.path)" as NSString
        if let hit = cache.object(forKey: key) { return hit }
        guard let url = try? await Originals.file(space, file.path, version: file.modifiedMs) else { return nil }
        let request = QLThumbnailGenerator.Request(fileAt: url, size: CGSize(width: 400, height: 400), scale: 2,
                                                   representationTypes: .thumbnail)
        let made = file.ext == "svg" ? await DrawingView.picture(of: url)
            : try? await QLThumbnailGenerator.shared.generateBestRepresentation(for: request).uiImage
        guard let image = made else { return nil }
        cache.setObject(image, forKey: key)
        return image
    }

    /// A picture large enough for a cover: the photo itself from home, made no larger than a screen shows.
    func large(_ space: String, _ file: FileItem) async -> UIImage? {
        let key = "large \(space)/\(file.path)" as NSString
        if let hit = cache.object(forKey: key) { return hit }
        guard let reply = try? await Core.device(file.preview != nil ? "file_preview" : "file_original", FileRef(space: space, path: file.path)), !reply.truncated,
              let source = CGImageSourceCreateWithData(reply.body as CFData, nil),
              let made = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: 1600,
              ] as CFDictionary) else { return nil }
        let image = UIImage(cgImage: made)
        cache.setObject(image, forKey: key)
        return image
    }

    /// Home's thumbnail of the file at `path`. Only for files home has one of: asking for another is a failed
    /// request in the owner's Activity.
    func image(_ space: String, _ path: String) async -> UIImage? {
        let key = "\(space)/\(path)" as NSString
        if let hit = cache.object(forKey: key) { return hit }
        guard let reply = try? await Core.device("file_thumbnail", FileRef(space: space, path: path)),
              let image = UIImage(data: reply.body) else { return nil }
        cache.setObject(image, forKey: key)
        return image
    }
}

/// A file's own bytes, read once into this app's caches so the system's viewers and the share sheet can open it, and
/// gone when the app starts again or this iPhone is disconnected.
enum Originals {
    private static let root = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("originals", isDirectory: true)

    static func clear() { try? FileManager.default.removeItem(at: root) }

    /// `version` is the file's modified time, so a file changed at home is read again. `progress` hears how much of a
    /// file longer than one range has been read.
    static func file(_ space: String, _ path: String, version: Double = 0,
                     progress: @MainActor (Double) -> Void = { _ in }) async throws -> URL {
        // Names come from the data center: keep them inside the cache folder.
        let parts = path.split(separator: "/", omittingEmptySubsequences: false)
        guard !space.isEmpty, !space.contains("/"), space != "..", space != ".",
              !parts.isEmpty, !parts.contains(where: { $0.isEmpty || $0 == "." || $0 == ".." }) else {
            throw Failure(code: "invalid", message: "invalid file path")
        }
        let folder = root.appendingPathComponent(space, isDirectory: true)
            .appendingPathComponent(String(Int64(version)), isDirectory: true)
        let url = folder.appendingPathComponent(path)
        if FileManager.default.fileExists(atPath: url.path) { return url }
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        // In 8 MiB ranges, the most the data center sends at once, into a file of its own until it is whole.
        let partial = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        FileManager.default.createFile(atPath: partial.path, contents: nil)
        let out = try FileHandle(forWritingTo: partial)
        defer { try? out.close(); try? FileManager.default.removeItem(at: partial) }
        var start = 0
        while true {
            let reply = try await Core.device("file_export", Export(space: space, path: path, range: [start, start + chunk - 1]))
            try out.write(contentsOf: reply.body)
            start += reply.body.count
            guard let total = reply.total, start < total, !reply.body.isEmpty else { break }
            await progress(Double(start) / Double(total))
        }
        try out.close()
        // The same file may have been read meanwhile for another view: either copy will do.
        if !FileManager.default.fileExists(atPath: url.path) { try FileManager.default.moveItem(at: partial, to: url) }
        return url
    }

    private static let chunk = 8 << 20

    private struct Export: Encodable {
        let space: String
        let path: String
        let range: [Int]
    }
}
