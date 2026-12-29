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

@main
struct OikomeApp: App {
    @State private var store = Store()
    @Environment(\.scenePhase) private var phase
    init() {
        Faces.register()
        Faces.navigationBar()
    }
    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(store)
                .preferredColorScheme(.light)
                .tint(Ink.ink)
                .task { await store.start() }
                .onChange(of: phase) { _, now in
                    if now == .active, store.started, store.status.paired { Task { await store.refresh() } }
                }
        }
    }
}

struct RootView: View {
    @Environment(Store.self) private var store
    var body: some View {
        if !store.started {
            Ink.paper.ignoresSafeArea()
        } else if store.status.paired {
            MainTabs()
        } else {
            WelcomeFlow()
        }
    }
}

/// The bar at the foot is the system's: three tabs, and search as a round button of its own.
struct MainTabs: View {
    @Environment(Store.self) private var store
    var body: some View {
        @Bindable var store = store
        TabView(selection: $store.tab) {
            Tab(value: .home) { Stack(tab: .home) { HomeView() } } label: { label("home", t("nav.home"), .home) }
            Tab(value: .collections) { Stack(tab: .collections) { CollectionsView() } } label: { label("collection", t("nav.collections"), .collections) }
            Tab(value: .discover) { Stack(tab: .discover) { DiscoverView() } } label: { label("discover", t("ios.discover"), .discover) }
            Tab(value: .search, role: .search) { Stack(tab: .search) { SearchView() } } label: { Label(t("palette.title"), image: "Glyphs/search") }
        }
        .modifier(GlassBar())
        .sheet(isPresented: $store.showComputer) { ComputerSheet() }
        .sheet(isPresented: $store.showSettings) { SettingsSheet() }
        .overlay {
            if let read = store.fetching {
                Reading(done: read).padding(24).background(.regularMaterial, in: RoundedRectangle(cornerRadius: Ink.card, style: .continuous))
            }
        }
    }

    /// The open tab's sign is filled, as the system's own are.
    private func label(_ glyph: String, _ title: String, _ tab: AppTab) -> some View {
        Label(title, image: "Glyphs/\(glyph)\(store.tab == tab ? "-fill" : "")")
    }
}

/// The glass bar from iOS 26 on. The system sets the search tab apart, as a round button of its own, only when choosing it
/// starts a search; and what scrolls under the bar fades out.
private struct GlassBar: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 26, *) { content.tabViewSearchActivation(.searchTabSelection).scrollEdgeEffectStyle(.soft, for: .bottom) }
        else { content }
    }
}

extension EnvironmentValues {
    @Entry var zoom: Namespace.ID? = nil
}

/// A tab's navigation stack: every page can open every other by its route.
struct Stack<Root: View>: View {
    let tab: AppTab
    @ViewBuilder let root: Root
    @Environment(Store.self) private var store
    @Namespace private var zoom
    var body: some View {
        NavigationStack(path: Binding { store.paths[tab] ?? [] } set: { store.paths[tab] = $0 }) {
            root.navigationDestination(for: Route.self) { route in
                RouteView(route: route).toolbar(route.fillsScreen ? .hidden : .automatic, for: .tabBar)
            }
        }
        .environment(\.zoom, zoom)
    }
}

struct RouteView: View {
    let route: Route
    @Environment(\.zoom) private var zoom
    var body: some View {
        switch route {
        case .collection(let space): CollectionView(space: space).modifier(ZoomIn(id: space, zoom: zoom))
        case .folder(let space, let path): FolderView(space: space, folder: path).modifier(ZoomIn(id: space + "/" + path, zoom: zoom))
        case .photo(let space, let path): PhotoViewer(space: space, start: path).modifier(ZoomIn(id: space + "/" + path, zoom: zoom))
        case .note(let space, let path): NoteReader(space: space, path: path).modifier(ZoomIn(id: space + "/" + path, zoom: zoom))
        case .sharedNote(let space, let file): NoteReader(space: space, path: file.path, shared: file)
        case .fileTable(let space, let path): TableScreen(source: .file(space, path)).modifier(ZoomIn(id: space + "/" + path, zoom: zoom))
        case .table(let space, let table): TableScreen(source: .table(space, table)).modifier(ZoomIn(id: space + "#" + table, zoom: zoom))
        case .pdf(let space, let path): DocumentScreen(space: space, path: path, pdf: true).modifier(ZoomIn(id: space + "/" + path, zoom: zoom))
        case .preview(let space, let path): DocumentScreen(space: space, path: path, pdf: false).modifier(ZoomIn(id: space + "/" + path, zoom: zoom))
        case .file(let space, let path): FileOpener(space: space, path: path)
        case .card(let id): CardScreen(id: id).modifier(ZoomIn(id: "card " + id, zoom: zoom))
        case .activity: ActivityView()
        }
    }
}

/// Where a file opens: each kind as itself, as the data center says it can be shown.
func route(_ space: String, _ file: FileItem) -> Route {
    if file.isPicture { return .photo(space, file.path) }
    switch file.view {
    case "read", "source": return .note(space, file.path)
    case "table": return .fileTable(space, file.path)
    case "pdf": return .pdf(space, file.path)
    default: return .preview(space, file.path)
    }
}
