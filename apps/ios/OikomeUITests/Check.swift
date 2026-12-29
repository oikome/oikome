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

/// The app against a data center filled by `apps/ios/scripts/app-check.mjs`, from pairing to disconnecting:
/// Home gives its chart's newest figure and draws the plugin's card, Discover finds last year's photo, a photo opens
/// and swipes back, search finds the note, and disconnecting brings back the pairing screen.
///
/// The names below are what that script writes. The pairing code comes in a file and goes to the app at
/// launch (debug builds pair from it); it is never printed.
final class Check: XCTestCase {
    private let memory = "Tram 28"
    private let photo = "Rooftops"
    private let word = "Alfama"
    private let note = "trip.md"

    func testPhone() throws {
        let env = ProcessInfo.processInfo.environment
        let file = try XCTUnwrap(env["OIKOME_PAIRING_QR_FILE"], "OIKOME_PAIRING_QR_FILE is not set")
        let app = XCUIApplication()
        app.launchEnvironment["OIKOME_DEBUG_PAIRING_QR"] = try String(contentsOfFile: file, encoding: .utf8)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        app.launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()

        XCTAssertTrue(app.tab(.home).waitForExistence(timeout: 60), "pairing never reached Home")
        // The file has two rows in September and one in October: the newest month's, and how far it is below the other.
        let chart = app.buttons["chart"].firstMatch
        XCTAssertTrue(chart.waitForExistence(timeout: 30), "Home shows no chart")
        let figure = NSPredicate(format: "label CONTAINS '1' AND label CONTAINS 'Oct' AND label CONTAINS '50%'")
        expectation(for: figure, evaluatedWith: chart)
        waitForExpectations(timeout: 30)
        // The Photo memories card labels its photo "<title>, <day>. Open <collection>".
        let card = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", memory + ", ")).firstMatch
        if !card.waitForExistence(timeout: 30) {
            print("home-tree:\n" + app.debugDescription)
            if let folder = env["OIKOME_FAILURES"] {
                try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: folder).appending(path: "home.png"))
            }
            XCTFail("the Photo memories card did not show last year's photo")
        }

        app.tab(.discover).tap()
        XCTAssertTrue(app.staticTexts[memory].waitForExistence(timeout: 30), "Discover did not find last year's photo")

        app.tab(.collections).tap()
        let collection = app.staticTexts["photos"].firstMatch
        XCTAssertTrue(collection.waitForExistence(timeout: 20))
        collection.tap()
        let tile = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", photo)).firstMatch
        XCTAssertTrue(tile.waitForExistence(timeout: 20), "the photos collection does not show its photos")
        tile.tap()
        XCTAssertTrue(app.staticTexts[photo].waitForExistence(timeout: 20), "the photo did not open")
        let picture = app.images["picture"].firstMatch
        XCTAssertTrue(picture.waitForExistence(timeout: 20), "the photo has no picture")
        picture.pinch(withScale: 2, velocity: 2)
        XCTAssertGreaterThan(picture.frame.width, app.frame.width * 1.2, "two fingers did not enlarge the photo")
        app.windows.firstMatch.tap()
        XCTAssertTrue(app.staticTexts[photo].waitForExistence(timeout: 10), "a tap did not bring the photo's caption back")
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5))
        edge.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5)))
        XCTAssertTrue(tile.waitForExistence(timeout: 10) && tile.isHittable, "swiping right did not go back to the collection")

        // Opened in the photos, search looks in them alone, until it is asked for everything.
        app.tab(.search).tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "search opened without its keyboard")
        app.typeText(word)
        let everything = app.buttons["Search everything"].firstMatch
        XCTAssertTrue(everything.waitForExistence(timeout: 20), "search in the photos did not stay in them")
        everything.tap()
        let hit = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", note)).firstMatch
        XCTAssertTrue(hit.waitForExistence(timeout: 20), "search did not find the note")
        hit.tap()
        XCTAssertTrue(app.staticTexts["Lisbon"].firstMatch.waitForExistence(timeout: 20), "the note did not open")
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.buttons["close"].firstMatch.tap()
        XCTAssertTrue(tile.waitForExistence(timeout: 10) && tile.isHittable, "closing search did not go back to the collection")

        app.tab(.home).tap()
        let settings = app.buttons["settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 10))
        settings.tap()
        let disconnect = app.buttons["disconnect"]
        XCTAssertTrue(disconnect.waitForExistence(timeout: 10))
        disconnect.tap()
        let confirm = app.buttons["Disconnect"].firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 10))
        confirm.tap()
        XCTAssertTrue(app.buttons["scan"].waitForExistence(timeout: 30), "disconnecting did not bring back the pairing screen")
    }
}
