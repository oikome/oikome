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
import JavaScriptCore

/// The apps' words (`packages/screens/src/i18n`), run as the web app runs them: `scripts/strings.mjs` builds the
/// catalogs into `web/strings.js`, and a sentence is its catalog's string, or its function called with the values.
enum Words {
    /// The language Oikome shows on this iPhone: iOS picks it from the app's localizations (`InfoPlist.xcstrings`).
    static let language = Bundle.main.preferredLocalizations.first ?? "en"
    static let locale = Locale(identifier: language)
    /// The language by its own name: "Deutsch", "简体中文".
    static let languageName = locale.localizedString(forIdentifier: language)?.capitalized(with: locale) ?? language

    private static let variables = ["en": "en", "en-GB": "enGB", "de": "de", "fr": "fr", "ja": "ja", "ko": "ko", "ru": "ru",
                                    "zh-Hans": "zhHans", "zh-Hant": "zhHant"]
    private static let lock = NSLock()
    private static var said: [String: String] = [:]
    private static let context = JSContext()
    private static let catalog: JSValue? = {
        guard let context, let url = Bundle.main.url(forResource: "strings", withExtension: "js", subdirectory: "web"),
              let script = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        context.evaluateScript(script)
        return context.objectForKeyedSubscript("oikomeStrings")?.objectForKeyedSubscript(variables[language] ?? "en")
    }()

    /// The sentence at `key`, or the key itself when the catalog has none.
    static func say(_ key: String, _ values: [Any]) -> String {
        lock.lock()
        defer { lock.unlock() }
        if values.isEmpty, let known = said[key] { return known }
        var value = catalog
        for part in key.split(separator: ".") { value = value?.objectForKeyedSubscript(String(part)) }
        guard let value, !value.isUndefined, !value.isNull else { return key }
        let text = value.isString ? value.toString() : value.call(withArguments: values)?.toString()
        guard let text, text != "undefined" else { return key }
        if values.isEmpty { said[key] = text }
        return text
    }
}

/// A sentence of the apps' catalogs by its path, such as `mobile.disconnect`, filled with its values in order
/// (strings and whole numbers).
func t(_ key: String, _ values: Any...) -> String {
    Words.say(key, values)
}
