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

/// What this iPhone finds in the owner's own data: pictures from this week in past years, and what contacts shared.
struct DiscoverView: View {
    @Environment(Store.self) private var store
    @Environment(\.zoom) private var zoom
    @State private var memories: [Memory] = []

    struct Memory: Identifiable {
        let space: String
        let file: FileItem
        let years: Int
        let gap: Int
        var id: String { space + "/" + file.path }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 40) {
                OfflineNotice().padding(.horizontal, 20)
                if !memories.isEmpty {
                    VStack(alignment: .leading, spacing: 16) {
                        SectionHeader(title: t("ios.pastYears"))
                        // Two go side by side; of more, the first is the large one.
                        if memories.count != 2 {
                            memory(memories[0]) {
                                PhotoCover(space: $0.space, picture: $0.file, title: t("ios.yearsAgo", $0.years),
                                           lines: [$0.file.givenTitle ?? "", $0.file.taken.map(Dates.readable) ?? ""])
                            }
                            .padding(.horizontal, 20)
                        }
                        if memories.count > 1 {
                            Shelf(items: Array(memories.dropFirst(memories.count == 2 ? 0 : 1)), width: 160) { item in
                                memory(item) { m in
                                    FaceCard(ratio: 1, title: t("ios.yearsAgo", m.years), meta: m.file.givenTitle ?? m.file.whenText, large: true, line: false) {
                                        FileFace(space: m.space, file: m.file)
                                    }
                                }
                            }
                        }
                    }
                }
                if !store.sharedWithYou.isEmpty {
                    VStack(alignment: .leading, spacing: 16) {
                        SectionHeader(title: t("ios.sharedWithYou"))
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12, alignment: .top), count: 2), spacing: 24) {
                            ForEach(store.sharedWithYou) { shared in
                                NavigationLink(value: Route.collection(shared.name)) { CollectionCard(space: shared, scale: 0.85) }
                                    .buttonStyle(CardPress())
                                    .modifier(ZoomSource(id: shared.name, zoom: zoom))
                                    .accessibilityIdentifier("collection")
                            }
                        }
                        .padding(.horizontal, 20)
                    }
                }
                Sentence(t(memories.isEmpty && store.sharedWithYou.isEmpty ? "ios.nothingToDiscover" : "ios.discoverNote"))
                    .font(.oSub).padding(.horizontal, 20)
            }
            .padding(.top, 8).padding(.bottom, 32)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Ink.paper)
        .navigationTitle(t("ios.discover")).toolbarTitleDisplayMode(.inlineLarge)
        .refreshable { await store.refresh(); await load() }
        .task(id: store.syncedAt) { await load() }
    }

    private func memory(_ m: Memory, @ViewBuilder card: (Memory) -> some View) -> some View {
        NavigationLink(value: Route.photo(m.space, m.file.path)) { card(m) }
            .buttonStyle(CardPress())
            .modifier(ZoomSource(id: m.id, zoom: zoom))
    }

    /// Photos taken within three days of today's date in an earlier year, the most recent years first.
    private func load() async {
        let calendar = Calendar(identifier: .gregorian)
        let today = calendar.startOfDay(for: Date())
        let year = calendar.component(.year, from: today)
        let days = (-3...3).compactMap { calendar.date(byAdding: .day, value: $0, to: today) }.map {
            String(format: "%02d-%02d", calendar.component(.month, from: $0), calendar.component(.day, from: $0))
        }
        let spaces = store.mine.filter { $0.inPlace != nil }.map(\.name)
        let found = await withTaskGroup(of: [Memory].self) { group in
            for space in spaces {
                group.addTask {
                    let listed = try? await listing(ListFiles(space: space, limit: 50, deep: true, kind: "image", takenOn: days))
                    return (listed?.files ?? []).compactMap { file in
                        guard let taken = file.taken.flatMap(Dates.date) else { return nil }
                        let y = calendar.component(.year, from: taken)
                        guard y < year,
                              let thisYear = calendar.date(from: DateComponents(year: year, month: calendar.component(.month, from: taken),
                                                                                day: calendar.component(.day, from: taken))),
                              let gap = calendar.dateComponents([.day], from: today, to: thisYear).day else { return nil }
                        return Memory(space: space, file: file, years: year - y, gap: abs(gap))
                    }
                }
            }
            return await group.reduce(into: []) { $0 += $1 }
        }
        memories = found.sorted { ($0.years, $0.gap) < ($1.years, $1.gap) }.prefix(12).map { $0 }
    }
}
