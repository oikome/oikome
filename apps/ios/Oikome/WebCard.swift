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
import WebKit
import UniformTypeIdentifiers

/// One of Home's cards drawn by the web app's own code (charts, totals, readings, plugins), in a web view whose pages
/// come from the app and whose calls go through the Rust core. A card shown on Home is a picture; on its own page it
/// can be touched.
struct WebCard: UIViewRepresentable {
    let card: String
    var full = false
    /// Whether it scrolls by itself, not with a page around it.
    var scrolls = true
    @Environment(Store.self) private var store

    func makeCoordinator() -> Bridge { Bridge() }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(AppPages(), forURLScheme: "oikome-app")
        config.setURLSchemeHandler(CorePages(command: "file"), forURLScheme: "oikome-file")
        config.setURLSchemeHandler(CorePages(command: "plugin_page"), forURLScheme: "oikome-plugin")
        config.userContentController.addScriptMessageHandler(context.coordinator, contentWorld: .page, name: "oikome")
        config.websiteDataStore = .nonPersistent()
        let view = WKWebView(frame: .zero, configuration: config)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.isScrollEnabled = full && scrolls
        view.scrollView.contentInsetAdjustmentBehavior = .never
        context.coordinator.open = { [weak store] href in store.map { Bridge.open(href, in: $0) } }
        var page = URLComponents(string: "oikome-app://app/index.html")!
        page.queryItems = [URLQueryItem(name: "card", value: card)] + (full ? [URLQueryItem(name: "full", value: "1")] : [])
        view.load(URLRequest(url: page.url!))
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}

    static func dismantleUIView(_ view: WKWebView, coordinator: Bridge) {
        view.configuration.userContentController.removeAllScriptMessageHandlers()
    }

    /// The pages' calls to the data center, and their taps on links.
    final class Bridge: NSObject, WKScriptMessageHandlerWithReply {
        var open: ((String) -> Void)?

        @MainActor
        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) async -> (Any?, String?) {
            // Every frame can reach a message handler: only the app's own page calls, never a plugin's page inside it.
            let origin = message.frameInfo.securityOrigin
            guard message.frameInfo.isMainFrame, origin.protocol == "oikome-app", origin.host == "app" else { return (nil, "not the app's page") }
            guard let call = message.body as? [String: Any] else { return (nil, "not a call") }
            if let href = call["open"] as? String { open?(href); return (["ok": true], nil) }
            guard let operation = call["operation"] as? String else { return (nil, "no operation") }
            do {
                let reply = try await Core.device(operation, JSON(call["body"]), jsonRows: false)
                return (["ok": true, "body": reply.body.base64EncodedString(), "contentType": reply.contentType,
                         "truncated": reply.truncated] as [String: Any], nil)
            } catch let failure as Failure {
                var said: [String: Any] = ["code": failure.code, "message": failure.message]
                if let reason = failure.reason { said["reason"] = reason }
                if let params = failure.params { said["params"] = params }
                return (["ok": false, "failure": said] as [String: Any], nil)
            } catch {
                return (["ok": false, "failure": ["code": "internal", "message": "\(error)"]] as [String: Any], nil)
            }
        }

        /// A link inside a card: a collection opens in Collections; anything else stays where it is.
        @MainActor static func open(_ href: String, in store: Store) {
            let parts = href.split(separator: "?")[0].split(separator: "/").map { $0.removingPercentEncoding ?? String($0) }
            if parts.count >= 2, parts[0] == "collections" { store.show(parts[1], folder: nil) }
        }
    }
}

/// The host page and its scripts, from the app's own `web` folder.
final class AppPages: NSObject, WKURLSchemeHandler {
    private let root = Bundle.main.resourceURL!.appendingPathComponent("web", isDirectory: true).standardizedFileURL

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        let file = root.appendingPathComponent(String(url.path.drop { $0 == "/" })).standardizedFileURL
        // Only files inside the app's web folder.
        guard file.path.hasPrefix(root.path + "/"), let data = try? Data(contentsOf: file) else {
            task.didReceive(HTTPURLResponse(url: url, statusCode: 404, httpVersion: nil, headerFields: [:])!)
            task.didFinish()
            return
        }
        let type = UTType(filenameExtension: file.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": type])!)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {}
}

/// Files of collections (`oikome-file`) and plugin pages (`oikome-plugin`), served by the Rust core with their
/// headers (a plugin page's CSP among them).
final class CorePages: NSObject, WKURLSchemeHandler {
    let command: String
    private var stopped = Set<ObjectIdentifier>()
    init(command: String) { self.command = command }

    private struct Request: Encodable {
        let path: String
        let range: String?
    }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        let id = ObjectIdentifier(task)
        let request = Request(path: url.path(percentEncoded: true), range: task.request.value(forHTTPHeaderField: "Range"))
        Task { @MainActor in
            let reply = try? await Core.invoke(command, request)
            guard !stopped.contains(id) else { stopped.remove(id); return }
            let status = reply?.status ?? 502
            task.didReceive(HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: reply?.headers ?? [:])!)
            task.didReceive(reply?.body ?? Data())
            task.didFinish()
        }
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) { stopped.insert(ObjectIdentifier(task)) }
}

/// A Home card on its own page, where it can be touched.
struct CardScreen: View {
    let id: String
    @Environment(Store.self) private var store
    /// Once drawn it stays, whatever becomes of the connection.
    @State private var drawn = false
    var body: some View {
        let chart = store.info?.homeCards?.first { $0.id == id }?.chart
        if let chart, let shape = ChartShape(chart), shape.isTile {
            ChartScreen(id: id, chart: chart, shape: shape)
        } else {
            Group {
                if drawn || store.status.connected { WebCard(card: id, full: true).onAppear { drawn = true } }
                else { Opening(failure: nil) }
            }
            .background(Ink.paper)
            .navigationTitle(chart?.name ?? String(id.drop { $0 != ":" }.dropFirst()))
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
