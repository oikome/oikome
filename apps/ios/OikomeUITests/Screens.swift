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

import XCTest

/// Walks the app's screens against a real data center, whatever it holds, and saves a picture of each, for review:
///
///     TEST_RUNNER_OIKOME_PAIRING_QR_FILE=<file holding the computer's pairing code>
///     TEST_RUNNER_OIKOME_SHOTS=<folder for the pictures>
///     TEST_RUNNER_OIKOME_LANGUAGE=<zh-Hans, optional>
///     TEST_RUNNER_OIKOME_SEARCH=<words to search for, optional>
///     TEST_RUNNER_OIKOME_ONLY=<collections to open, by name, commas between; all when left out>
///     TEST_RUNNER_OIKOME_HOME=<process id of the data center, for the pictures taken while it can't be reached>
///     xcodebuild test -scheme Oikome -destination 'platform=iOS Simulator,…'
///
/// The code is read from its file and handed to the app at launch (debug builds pair from it), never printed.
final class Screens: XCTestCase {
    private var app: XCUIApplication!
    private var shots: URL!
    private var words: String?
    private var only: [String]?
    private var count = 0

    override func setUpWithError() throws {
        continueAfterFailure = true
        let env = ProcessInfo.processInfo.environment
        try XCTSkipIf(env["OIKOME_SHOTS"] == nil, "pictures are taken only when OIKOME_SHOTS names a folder")
        shots = URL(fileURLWithPath: try XCTUnwrap(env["OIKOME_SHOTS"]))
        words = env["OIKOME_SEARCH"]
        only = env["OIKOME_ONLY"]?.components(separatedBy: ",")
        try FileManager.default.createDirectory(at: shots, withIntermediateDirectories: true)
        app = XCUIApplication()
        if let file = env["OIKOME_PAIRING_QR_FILE"] {
            app.launchEnvironment["OIKOME_DEBUG_PAIRING_QR"] = try String(contentsOfFile: file, encoding: .utf8)
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let language = env["OIKOME_LANGUAGE"] {
            app.launchArguments += ["-AppleLanguages", "(\(language))", "-AppleLocale", language.replacingOccurrences(of: "-", with: "_")]
        }
    }

    /// Home from its top to its end, its two panels, and one of each kind of card opened.
    func testHome() throws {
        open()
        shot("home")
        for panel in ["status", "settings"] {
            app.buttons[panel].tap(); settle(2)
            shot(panel)
            app.swipeUp(); settle(); shot("\(panel)-down")
            app.buttons["close"].firstMatch.tap(); settle(1.5)
        }
        var opened = Set<String>()
        for _ in 0..<4 {
            for identifier in ["activity", "update", "chart", "card"] where !opened.contains(identifier) {
                let found = app.buttons.matching(identifier: identifier).firstMatch
                // Clear of the bar at the foot, which covers the end of the page.
                guard found.exists, found.isHittable, found.frame.midY < app.tab(.home).frame.minY else { continue }
                opened.insert(identifier)
                found.tap(); settle(3)
                shot(identifier)
                back()
            }
            app.swipeUp(); settle(); shot("home-down")
        }
    }

    /// Every collection, a folder of each and its first files.
    func testCollections() throws {
        open(.collections)
        shot("collections")
        var collections = Set<String>()
        for index in 1...10 {
            guard let card = next("collection", not: &collections) else { break }
            if let only, !only.contains(where: card.label.contains) { continue }
            card.tap(); settle(3)
            inside("collection-\(index)")
            back()
        }
        shot("collections-end")
    }

    /// Discover and what a contact shared, then search.
    func testDiscoverAndSearch() throws {
        open(.discover)
        shot("discover")
        app.swipeUp(); settle(); shot("discover-down")
        var shared = Set<String>()
        if let card = next("collection", not: &shared) { card.tap(); settle(3); inside("shared"); back() }

        app.tab(.search).tap(); settle(2)
        shot("search")
        if let words {
            app.typeText(words); settle(3)
            shot("search-results")
            app.swipeUp(); settle(); shot("search-results-down")
        }
    }

    /// The three tabs, the computer's panel and a collection opened while the data center can't be reached: its process is
    /// held still meanwhile.
    func testOutOfReach() throws {
        let home = try XCTUnwrap(ProcessInfo.processInfo.environment["OIKOME_HOME"].flatMap(pid_t.init).flatMap { $0 > 1 ? $0 : nil })
        open()
        XCTAssertEqual(kill(home, SIGSTOP), 0, "the data center could not be held still")
        defer { kill(home, SIGCONT) }
        // Coming to the front is when the app asks home again.
        XCUIDevice.shared.press(.home); settle(2)
        app.activate()
        XCTAssertTrue(app.descendants(matching: .any)["offline"].firstMatch.waitForExistence(timeout: 90), "the app never said it can't reach home")
        shot("home-offline")
        app.buttons["status"].tap(); settle(2); shot("status-offline")
        app.buttons["close"].firstMatch.tap(); settle(1.5)
        for tab in [XCUIApplication.Tab.collections, .discover] {
            app.tab(tab).tap(); settle(2)
            shot("\(tab)-offline")
        }
        app.tab(.collections).tap(); settle()
        app.buttons["collection"].firstMatch.tap(); settle(2); shot("collection-offline")
    }

    /// Starts the app on one of its tabs.
    private func open(_ tab: XCUIApplication.Tab = .home) {
        app.launch()
        XCTAssertTrue(app.tab(.home).waitForExistence(timeout: 60), "the app never reached its tabs")
        settle(4)
        app.tab(tab).tap(); settle(3)
    }

    /// A collection or folder as it opens, then its first folder and its first files, then further down. Nothing
    /// here pulls the page down: a pull at the top of a page that zoomed open takes it away.
    private func inside(_ name: String, folders: Bool = true) {
        shot(name)
        var seen = Set<String>()
        if folders, let folder = next("folder", not: &seen, swipes: 1) {
            folder.tap(); settle(2)
            inside("\(name)-folder", folders: false)
            back()
        }
        for index in 1...2 {
            guard let file = next("file", not: &seen, swipes: 2) else { break }
            file.tap(); settle(3)
            shot("\(name)-file-\(index)")
            back()
        }
        app.swipeUp(); settle(); shot("\(name)-down")
    }

    /// The next button with this identifier that can be tapped and has not been opened, scrolling down to find it.
    /// Buttons are told apart by what they say, since a list makes and drops them as it scrolls.
    private func next(_ identifier: String, not seen: inout Set<String>, swipes: Int = 4) -> XCUIElement? {
        for turn in 0...swipes {
            if turn > 0 { app.swipeUp(velocity: .slow); settle(0.8) }
            let found = app.buttons.matching(identifier: identifier).allElementsBoundByIndex
                .first { $0.isHittable && !seen.contains($0.label) }
            if let found { seen.insert(found.label); return found }
        }
        return nil
    }

    /// Back one page, by the bar's own button, or out of a sheet; a page that hides its bar goes back with a drag from
    /// the left edge.
    private func back() {
        let button = app.navigationBars.buttons["BackButton"].firstMatch
        if app.buttons["close"].exists {
            app.buttons["close"].firstMatch.tap()
        } else if button.exists && button.isHittable {
            button.tap()
        } else {
            let screen = app.windows.firstMatch
            screen.coordinate(withNormalizedOffset: CGVector(dx: 0.0, dy: 0.5)).withOffset(CGVector(dx: 2, dy: 0))
                .press(forDuration: 0.05, thenDragTo: screen.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5)))
        }
        settle(1.5)
    }

    private func settle(_ seconds: TimeInterval = 1.2) {
        Thread.sleep(forTimeInterval: seconds)
    }

    private func shot(_ name: String) {
        count += 1
        let label = String(format: "%02d-%@", count, name)
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: shots.appendingPathComponent("\(label).png"))
        save(label, app.debugDescription)
    }

    private func save(_ name: String, _ text: String) {
        try? text.write(to: shots.appendingPathComponent("\(name).txt"), atomically: true, encoding: .utf8)
    }
}

extension XCUIApplication {
    enum Tab: Int { case home, collections, discover, search }
    /// A button of the bar at the foot, by its place: the system gives it its identifier only once the bar is drawn again.
    func tab(_ tab: Tab) -> XCUIElement { tabBars.buttons.element(boundBy: tab.rawValue) }
}
