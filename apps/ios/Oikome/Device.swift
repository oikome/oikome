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

/// The computer this iPhone looks into: whether it can be reached and how, how much room it has, who has been looking.
struct ComputerSheet: View {
    @Environment(Store.self) private var store

    var body: some View {
        let status = store.status
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 32) {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 8) {
                            ConnectionDot(connected: status.connected, size: 8)
                            Text(store.stateWords).font(.oSub).foregroundStyle(Ink.ink)
                        }
                        if status.state == "offline" {
                            Sentence(t("mobile.offlineNext")).font(.oSub)
                        } else if !status.connected {
                            Sentence(status.why, color: Ink.signal).font(.oSub)
                        }
                    }
                    .padding(.horizontal, 20)

                    InfoRows(rows: [
                        (t("ios.connection"), status.connected ? t(status.state == "home" ? "ios.sameNetwork" : "ios.overInternet") : ""),
                        (t("ios.lastSynced"), store.syncedAt.map(Dates.moment) ?? ""),
                    ])

                    if !store.storages.isEmpty {
                        VStack(alignment: .leading, spacing: 16) {
                            SectionHeader(title: t("nav.places"))
                            VStack(spacing: 20) { ForEach(store.storages) { StorageRow(storage: $0) } }.padding(.horizontal, 20)
                        }
                    }

                    if !store.others.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            SectionHeader(title: t("home.activity")) {
                                NavigationLink(value: Route.activity) { MoreLabel(t("home.seeAll")) }.buttonStyle(.plain)
                            }
                            CardList(items: Array(Activity.told(store.others).prefix(3)), inset: 64) { ActivityRow(item: $0) }
                        }
                    }
                }
                .padding(.top, 4).padding(.bottom, 32)
            }
            .background(Ink.paper)
            .navigationTitle(store.homeName).toolbarTitleDisplayMode(.inlineLarge)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { CloseButton() } }
            .navigationDestination(for: Route.self) { RouteView(route: $0) }
        }
        .presentationDetents([.medium, .large])
    }
}

/// A place the data center keeps things in, and how full it is.
struct StorageRow: View {
    let storage: Storage
    @Environment(Store.self) private var store
    private var used: (bytes: Double, total: Double)? {
        guard let free = storage.freeBytes, let total = storage.totalBytes, total > 0 else { return nil }
        return (total - free, total)
    }

    var body: some View {
        HStack(spacing: 12) {
            Glyph(placeGlyph(storage.type), size: 24).frame(width: 32)
            VStack(alignment: .leading, spacing: 8) {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline) { name; Spacer(); room }
                    VStack(alignment: .leading, spacing: 2) { name; room }
                }
                if let used {
                    GeometryReader { place in
                        Capsule().fill(Ink.line)
                        Capsule().fill(storage.nearlyFull ? Ink.signal : Ink.ink).frame(width: place.size.width * used.bytes / used.total)
                    }
                    .frame(height: 4)
                }
            }
        }
        .foregroundStyle(Ink.ink)
        .accessibilityElement(children: .combine)
    }

    private var name: some View { Text(store.title(of: storage)).font(.oTitle).lineLimit(1) }

    @ViewBuilder private var room: some View {
        if let used {
            Text(usedOfTotal(used.bytes, used.total)).font(.oSub).foregroundStyle(storage.nearlyFull ? Ink.signal : Ink.ink2).lineLimit(1)
                .accessibilityLabel(t("storage.usedShare", Int((used.bytes / used.total * 100).rounded())))
        }
    }
}

/// This iPhone's own settings: what it may do, its language, the versions on both sides, and leaving the data center.
struct SettingsSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.openURL) private var openURL
    @State private var confirm = false
    @State private var failure: Failure?

    var body: some View {
        let status = store.status
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 32) {
                    group(t("mobile.thisPhone"), note: t("ios.viewOnlyBody")) {
                        InfoRows(rows: [
                            (t("ios.access"), t("ios.viewOnly")),
                            (t("ios.pairedWith"), store.homeName),
                            (t("ios.paired"), store.device.map { Date(timeIntervalSince1970: $0.addedAtMs / 1000).formatted(date: .abbreviated, time: .omitted) } ?? ""),
                        ])
                    }
                    group(t("onboarding.language")) {
                        Button {
                            // iOS keeps each app's language in its own settings.
                            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                        } label: {
                            HStack {
                                Text(Words.languageName).font(.oSub).foregroundStyle(Ink.ink)
                                Spacer()
                                Chevron()
                            }
                            .padding(.horizontal, 16).frame(minHeight: 48).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain).inkCard().padding(.horizontal, 20)
                        .accessibilityIdentifier("language")
                    }
                    group(t("plugins.about")) {
                        InfoRows(rows: [(t("mobile.phoneVersion"), status.appVersion), (t("mobile.nodeVersion"), status.homeVersion)])
                    }
                    VStack(alignment: .leading, spacing: 12) {
                        if let failure { Unreachable(failure: failure) }
                        Button { confirm = true } label: {
                            Text(t("mobile.disconnect")).font(.oTitle).foregroundStyle(Ink.signal)
                                .frame(maxWidth: .infinity, minHeight: 48).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain).inkCard().padding(.horizontal, 20)
                        .accessibilityIdentifier("disconnect")
                    }
                }
                .padding(.top, 8).padding(.bottom, 32)
            }
            .background(Ink.paper)
            .navigationTitle(t("nav.settings")).toolbarTitleDisplayMode(.inlineLarge)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { CloseButton() } }
            .confirmationDialog(t("mobile.disconnectTitle"), isPresented: $confirm, titleVisibility: .visible) {
                Button(t("ios.disconnect"), role: .destructive) { Task { await disconnect(reachable: status.connected) } }
            } message: {
                Text(status.connected ? t("mobile.disconnectBody") : t("mobile.forgetBody"))
            }
        }
        .presentationDetents([.large])
    }

    private func group(_ title: String, note: String = "", @ViewBuilder rows: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.oSmall).foregroundStyle(Ink.ink2).padding(.horizontal, 36)
            rows()
            if !note.isEmpty {
                Sentence(note).font(.oSmall).padding(.horizontal, 36)
            }
        }
    }

    /// Revoke this iPhone at home; when home can't be reached, forget it here and say how to remove it there.
    private func disconnect(reachable: Bool) async {
        do {
            if reachable { try await store.disconnect() } else { try await store.forget() }
        } catch let error as Failure {
            if error.reason == "unreachable", (try? await store.forget()) != nil { return }
            failure = error
        } catch {}
    }
}

/// Who opened what in the data center: people, agents and the owner's devices.
struct ActivityView: View {
    @Environment(Store.self) private var store
    @State private var who = ""
    @State private var items: [AccessItem] = []
    @State private var more = true
    @State private var failure: Failure?

    private static let page = 50

    var body: some View {
        let shown = Activity.told(items.filter {
            switch who {
            case "people": $0.who == "person"
            case "agents": $0.who == "assistant" || $0.who == "plugin"
            case "you": $0.who == "device" || $0.who == "you"
            default: true
            }
        })
        let days = shown.reduce(into: [Date]()) { all, item in
            let day = Calendar.current.startOfDay(for: item.at)
            if all.last != day { all.append(day) }
        }
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 24) {
                TextTabs(tabs: [("all", t("ios.all")), ("people", t("activity.people")), ("agents", t("activity.assistants")), ("you", t("activity.you"))],
                         selection: $who)
                ForEach(days, id: \.self) { day in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(dayName(day))
                            .font(.oSmall).foregroundStyle(Ink.ink2).padding(.horizontal, 20)
                        CardList(items: shown.filter { Calendar.current.isDate($0.at, inSameDayAs: day) }, inset: 64) { ActivityRow(item: $0) }
                    }
                }
                if items.isEmpty || failure != nil { Unreachable(failure: failure) }
                if more {
                    ProgressView().frame(maxWidth: .infinity).task(id: items.count) { await load() }
                } else if failure == nil {
                    Text(t("ios.keptFor", store.homeName)).font(.oSmall).foregroundStyle(Ink.ink2)
                        .padding(.horizontal, 20).padding(.bottom, 24)
                }
            }
        }
        .background(Ink.paper)
        .navigationTitle(t("nav.activity"))
        // Opens on others when there are any: the owner's own reads are most of the lines.
        .onAppear {
            guard who.isEmpty else { return }
            who = store.others.contains { $0.who == "person" } ? "people" : store.others.isEmpty ? "all" : "agents"
        }
        .refreshable { items = []; failure = nil; more = true }
    }

    private func dayName(_ day: Date) -> String {
        if Calendar.current.isDateInToday(day) { return t("ios.today") }
        if Calendar.current.isDateInYesterday(day) { return t("ios.yesterday") }
        return day.formatted(date: .complete, time: .omitted)
    }

    private struct Page: Encodable {
        let limit: Int
        let beforeId: Int?
    }

    private func load() async {
        do {
            let page = try await Core.call("list_access", Page(limit: Self.page, beforeId: items.last?.id), as: [AccessItem].self)
            items += page; failure = nil
            more = page.count == Self.page
        } catch let error as Failure { failure = error; more = false } catch {}
    }
}
