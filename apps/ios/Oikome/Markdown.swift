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

enum MDBlock: Hashable {
    case heading(Int, String)
    case paragraph(String)
    case bullet(String)
    case numbered(String, String)
    case image(String, String)
    case table([[String]])
    case code(String)
    case quote(String)
    case rule
}

enum Markdown {
    static func blocks(_ source: String) -> [MDBlock] {
        var lines = source.components(separatedBy: "\n")
        if lines.first == "---", let end = lines.dropFirst().firstIndex(of: "---") { lines.removeSubrange(0...end) }
        var out: [MDBlock] = [], para: [String] = [], i = 0
        func flush() { if !para.isEmpty { out.append(.paragraph(para.joined(separator: " "))); para = [] } }
        while i < lines.count {
            let line = lines[i].trimmingCharacters(in: .whitespaces)
            let level = line.prefix(while: { $0 == "#" }).count
            if line.isEmpty { flush()
            } else if line.hasPrefix("```") {
                flush(); var code: [String] = []; i += 1
                while i < lines.count, !lines[i].hasPrefix("```") { code.append(lines[i]); i += 1 }
                out.append(.code(code.joined(separator: "\n")))
            } else if level > 0, level <= 4, line.dropFirst(level).hasPrefix(" ") {
                flush(); out.append(.heading(level, String(line.dropFirst(level + 1))))
            } else if line.hasPrefix("!["), let close = line.firstIndex(of: "]"), let open = line[close...].firstIndex(of: "("), line.hasSuffix(")") {
                flush()
                let alt = String(line[line.index(line.startIndex, offsetBy: 2)..<close])
                let src = String(line[line.index(after: open)..<line.index(before: line.endIndex)])
                out.append(.image(alt, src))
            } else if line.hasPrefix("|") {
                flush(); var rows: [[String]] = []
                while i < lines.count, lines[i].trimmingCharacters(in: .whitespaces).hasPrefix("|") {
                    let cells = lines[i].trimmingCharacters(in: .whitespaces).split(separator: "|", omittingEmptySubsequences: false)
                        .dropFirst().dropLast().map { $0.trimmingCharacters(in: .whitespaces) }
                    if !cells.allSatisfy({ $0.allSatisfy { "-: ".contains($0) } }) { rows.append(cells) }
                    i += 1
                }
                out.append(.table(rows)); continue
            } else if line.hasPrefix("- ") || line.hasPrefix("* ") {
                flush(); out.append(.bullet(String(line.dropFirst(2))))
            } else if let dot = line.firstIndex(of: "."), line[..<dot].allSatisfy(\.isNumber), !line[..<dot].isEmpty, line[dot...].hasPrefix(". ") {
                flush(); out.append(.numbered(String(line[..<dot]), String(line[line.index(dot, offsetBy: 2)...])))
            } else if line.hasPrefix("> ") {
                flush(); out.append(.quote(String(line.dropFirst(2))))
            } else if line == "---" || line == "***" {
                flush(); out.append(.rule)
            } else { para.append(line) }
            i += 1
        }
        flush()
        return out
    }

    static func inline(_ s: String) -> AttributedString {
        (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
    }

    static func plain(_ s: String) -> String { String(inline(s).characters) }
}

/// A note, read like an article: the owner's words first, set in the brand's face.
struct MarkdownView: View {
    let blocks: [MDBlock]
    let space: String
    /// The folder the note lives in, for its pictures.
    let base: String

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in view(block) }
        }
    }

    @ViewBuilder private func view(_ block: MDBlock) -> some View {
        switch block {
        case .heading(let level, let s):
            Text(Markdown.inline(s))
                .font(level == 1 ? .oCover : level == 2 ? .oHeading : .sans(17, Font.heavy, .headline))
                .foregroundStyle(Ink.ink)
                .padding(.top, level == 1 ? 0 : 12)
        case .paragraph(let s):
            Text(Markdown.inline(s)).font(.oBody).foregroundStyle(Ink.ink).lineSpacing(5)
        case .bullet(let s):
            // A task of a list keeps its box, ticked or not, where another line has its dash.
            let done = s.hasPrefix("[ ] ") ? false : s.hasPrefix("[x] ") || s.hasPrefix("[X] ") ? true : nil
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if let done {
                    Image(systemName: done ? "checkmark.square" : "square").font(.system(size: 15))
                        .foregroundStyle(done ? Ink.ink : Ink.ink2)
                } else {
                    Text("–").font(.oBody).foregroundStyle(Ink.ink2)
                }
                Text(Markdown.inline(done == nil ? s : String(s.dropFirst(4)))).font(.oBody).lineSpacing(5)
            }
        case .numbered(let n, let s):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(n).font(.oSub).foregroundStyle(Ink.ink2).frame(minWidth: 16, alignment: .trailing)
                Text(Markdown.inline(s)).font(.oBody).lineSpacing(5)
            }
        case .image(let alt, let src):
            VStack(alignment: .leading, spacing: 8) {
                if let path = Markdown.resolve(src, in: base) { NotePicture(space: space, path: path) }
                if !alt.isEmpty { Text(alt).font(.oSmall).foregroundStyle(Ink.ink2) }
            }
            .padding(.vertical, 4)
        case .table(let rows):
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { r, row in
                    HStack(alignment: .top, spacing: 12) {
                        ForEach(Array(row.enumerated()), id: \.offset) { c, cell in
                            Text(Markdown.inline(cell))
                                .font(c == 0 ? .oLabel : .oSub)
                                .foregroundStyle(c == 0 ? Ink.ink2 : Ink.ink)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    .padding(.vertical, 8)
                    if r < rows.count - 1 { Hairline(color: Ink.line2) }
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 4).inkCard()
        case .code(let s):
            Text(s).font(.oData).foregroundStyle(Ink.ink).padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Ink.sunk, in: RoundedRectangle(cornerRadius: 8))
        case .quote(let s):
            HStack(spacing: 12) {
                Rectangle().fill(Ink.ink).frame(width: 2)
                Text(Markdown.inline(s)).font(.oBody).foregroundStyle(Ink.ink2)
            }
        case .rule:
            Hairline()
        }
    }
}

/// A picture a note shows, read from the note's collection at home.
struct NotePicture: View {
    let space: String
    let path: String
    @State private var image: UIImage?
    @State private var missing = false
    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image).resizable().scaledToFit()
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Ink.line, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
            } else if !missing {
                // Its place while it is read. The read starts from here: a view with nothing in it would never start it.
                RoundedRectangle(cornerRadius: 8).fill(Ink.sunk).aspectRatio(1.6, contentMode: .fit)
            }
        }
        .task(id: path) {
            if let url = try? await Originals.file(space, path) { image = UIImage(contentsOfFile: url.path) }
            missing = image == nil
        }
    }
}

extension Markdown {
    /// A picture's path in its collection, from where the note is; nil for pictures on the web or outside the collection.
    static func resolve(_ src: String, in base: String) -> String? {
        let link = (src.removingPercentEncoding ?? src).split(separator: " ").first.map(String.init) ?? src
        guard !link.contains("://"), !link.hasPrefix("/"), !link.hasPrefix("data:") else { return nil }
        var parts = base.split(separator: "/").map(String.init)
        for part in link.split(separator: "/").map(String.init) {
            switch part {
            case ".": continue
            case "..": if parts.isEmpty { return nil } else { parts.removeLast() }
            default: parts.append(part)
            }
        }
        return parts.isEmpty ? nil : parts.joined(separator: "/")
    }
}
