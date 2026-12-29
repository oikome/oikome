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

/// Activity in words, as the web app writes it (`packages/screens/src/screens/Activity.tsx`).
enum Activity {
    /// Who it was, by name: you, a person, one of your devices (this one as This iPhone), an agent, a plugin, or
    /// someone with no name here.
    static func who(_ item: AccessItem, own: String? = nil) -> String {
        if item.who == "device", let own, item.did == own { return t("mobile.thisPhone") }
        switch item.who {
        case "you": return t("common.you")
        case "plugin": return item.name ?? t("activity.removedPlugin")
        case "assistant": return item.name ?? t("activity.removedAssistant")
        case "person", "device": return item.name ?? t("activity.unknown")
        default: return t("activity.unknown")
        }
    }

    private static func lends(_ item: AccessItem) -> Bool {
        item.method == "do_exchange:oikome.compute" || item.method == "do_action:oikome.compute_methods"
    }

    /// One line of the log, in words: "Sam read lisbon-photos".
    static func sentence(_ item: AccessItem, own: String? = nil) -> String {
        let name = who(item, own: own)
        let ok = item.outcome == "allowed"
        if lends(item) {
            if item.outcome == "denied" { return t("activity.turnedAwayCompute", name) }
            if item.outcome == "failed" { return t("activity.taskFailed", name) }
            return item.method == "do_exchange:oikome.compute" ? t("activity.ranTask", name) : t("activity.checkedLending", name)
        }
        let what = item.spaces.isEmpty ? t("activity.yourData")
            // A device's line of a minute names what every screen it showed read: the first two, then how many more.
            : item.who == "device" && item.spaces.count > 3 ? t("sharing.namesAndMore", Array(item.spaces.prefix(2)), item.spaces.count - 2)
            : names(item.spaces)
        let detail = item.detail ?? ""
        switch item.method {
        case "connect": return t("activity.turnedAwayOutside", name)
        case "assistant_authenticate": return t("activity.turnedAwayAgent", name)
        case "owner_setup": return t("activity.setUp", name)
        case "owner_examples": return t("activity.addedExamples", name, what)
        case "owner_key": return t("activity.savedKey", name)
        case "owner_computed_on": return t("activity.workedOut", name, what, detail)
        case "do_action:oikome.deliver_invite": return ok ? t("activity.sentInvite", name) : t("activity.inviteTurnedAway", name)
        case "plugin_network":
            if ok { return t("activity.pluginConnected", name, detail) }
            if item.outcome == "denied" { return t("activity.pluginNetworkRefused", name, detail, item.reason ?? "refused") }
            return t("activity.pluginNetworkFailed", name, detail, item.reason ?? "failed")
        case "plugin_read": return ok ? t("activity.readForCard", name, what) : t("activity.pluginRefused", name, what)
        default: break
        }
        if ok {
            let skill = detail.split(separator: "/").first.map(String.init) ?? ""
            switch item.method {
            case "assistant_search": return t("activity.searched", name, what, detail)
            case "assistant_read": return t("activity.readRows", name, what, item.count)
            case "assistant_chart": return t("activity.charted", name, what)
            case "assistant_save_chart": return t("activity.savedChart", name, what, detail)
            case "assistant_organize": return t("activity.organized", name, what)
            case "assistant_skill", "do_action:oikome.get_skill": return t("activity.gotSkill", name, skill)
            case "do_action:oikome.list_skills": return t("activity.sawSkills", name)
            default: break
            }
        }
        if item.outcome == "denied" { return t("activity.turnedAway", name, what) }
        if item.outcome == "failed" { return t("activity.failed", name, what) }
        if item.method == "do_action:oikome.snapshot" { return t("activity.copied", name, what) }
        if item.method == "do_get" { return t("activity.read", name, what) }
        return t("activity.browsed", name, what)
    }

    /// Collection names in a sentence, as the web app joins them.
    static func names(_ list: [String]) -> String {
        let cjk = ["zh", "ja"].contains(Locale.current.language.languageCode?.identifier ?? "")
        return list.joined(separator: cjk ? "、" : ", ")
    }

    /// The lines of a list as its reader needs them: what one of the owner's devices looked at within a minute is
    /// one line naming each collection, since every screen it shows is several requests at home, each a line there.
    static func told(_ items: [AccessItem]) -> [AccessItem] {
        var out: [AccessItem] = []
        var lines: [String: Int] = [:]
        for item in items {
            guard item.who == "device", item.outcome == "allowed" else { out.append(item); continue }
            let key = "\(item.did ?? "") \(Int(item.atMs / 60_000))"
            if let line = lines[key] {
                out[line].spaces = (out[line].spaces + item.spaces.filter { !out[line].spaces.contains($0) })
                    .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
            } else {
                lines[key] = out.count
                out.append(item)
            }
        }
        return out
    }

    /// Who else looked today: at most two names, then how many more.
    static func whoLine(_ names: [String]) -> String {
        switch names.count {
        case 1: return t("ios.oneLooked", names[0])
        case 2: return t("ios.twoLooked", names[0], names[1])
        default: return t("ios.manyLooked", names[0], names[1], names.count - 2)
        }
    }
}
