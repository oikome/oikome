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
import CoreText

/// Ink, Oikome's default style: black ink on snow white, hairlines and one soft shadow under cards,
/// table cells in a mono face, crimson only for what needs the owner.
enum Ink {
    static let paper = Color(red: 252 / 255, green: 252 / 255, blue: 251 / 255)
    static let raised = Color.white
    static let sunk = Color(red: 246 / 255, green: 246 / 255, blue: 244 / 255)
    static let ink = Color(red: 20 / 255, green: 19 / 255, blue: 16 / 255)
    static let ink2 = ink.opacity(0.62)
    static let ink4 = ink.opacity(0.32)
    static let line = ink.opacity(0.13)
    static let line2 = ink.opacity(0.07)
    static let signal = Color(red: 204 / 255, green: 43 / 255, blue: 69 / 255)
    /// Corner radii: a card, the photo a page opens on, a picture in a row.
    static let card: CGFloat = 16
    static let cover: CGFloat = 28
    static let thumb: CGFloat = 8
}

enum Faces {
    static func register() {
        let urls = Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? []
        for url in urls { CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil) }
    }

    /// The bar at the top: nothing but its buttons while a page is at its top, paper over a hairline once it scrolls.
    static func navigationBar() {
        let ink = UIColor(Ink.ink)
        let top = UINavigationBarAppearance(), scrolled = UINavigationBarAppearance()
        top.configureWithTransparentBackground()
        scrolled.configureWithOpaqueBackground()
        scrolled.backgroundColor = UIColor(Ink.paper)
        scrolled.shadowColor = UIColor(Ink.line)
        // iOS starts a large title at its 16 pt margin on iPhones narrower than 414 pt; pages start 20 pt in.
        let margin = NSMutableParagraphStyle()
        margin.firstLineHeadIndent = UIScreen.main.bounds.width < 414 ? 4 : 0
        for look in [top, scrolled] {
            if let large = UIFont(name: "IBMPlexSans-\(Font.heavy)", size: 34) {
                look.largeTitleTextAttributes = [.font: large, .foregroundColor: ink, .paragraphStyle: margin]
            }
            if let inline = UIFont(name: "IBMPlexSans-\(Font.heavy)", size: 17) {
                look.titleTextAttributes = [.font: inline, .foregroundColor: ink]
            }
        }
        UINavigationBar.appearance().scrollEdgeAppearance = top
        UINavigationBar.appearance().standardAppearance = scrolled
        UINavigationBar.appearance().compactAppearance = scrolled
    }
}

extension Font {
    static func sans(_ size: CGFloat, _ weight: String = "Regular", _ style: Font.TextStyle = .body) -> Font {
        .custom("IBMPlexSans-\(weight)", size: size, relativeTo: style)
    }
    /// The weight of headings: SemiBold, and Medium in Chinese, Japanese and Korean, whose strokes are dense as they are.
    static let heavy = ["zh", "ja", "ko"].contains(where: Words.language.hasPrefix) ? "Medium" : "SemiBold"

    // The type scale: Apple's text styles in IBM Plex. Nothing on a page is set in another size.
    static let oDisplay = sans(34, heavy, .largeTitle)
    static let oCover = sans(28, heavy, .title)
    static let oHeading = sans(22, heavy, .title2)
    static let oTitle = sans(17, "Medium", .headline)
    static let oBody = sans(17, "Regular", .body)
    static let oLabel = sans(15, "Medium", .subheadline)
    static let oSub = sans(15, "Regular", .subheadline)
    static let oSmall = sans(13, "Regular", .footnote)
    static let oData = Font.custom("IBMPlexMono-Regular", size: 15, relativeTo: .subheadline)
    /// The letter in a person's circle.
    static let oInitial = sans(13, heavy, .footnote)
}

struct Hairline: View {
    @Environment(\.displayScale) private var scale
    var color = Ink.line
    var body: some View { Rectangle().fill(color).frame(height: 1 / scale) }
}

extension View {
    /// A white sheet on the paper, with a card's edge.
    func inkCard(_ radius: CGFloat = Ink.card) -> some View {
        background(Ink.raised, in: RoundedRectangle(cornerRadius: radius, style: .continuous)).paperEdge(radius)
    }
}

struct SectionHeader<Trailing: View>: View {
    let title: String
    @ViewBuilder var trailing: Trailing
    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title).font(.oHeading).tracking(-0.4).foregroundStyle(Ink.ink).accessibilityAddTraits(.isHeader)
            Spacer()
            // What is tapped is taller than its words; the heading's row is not.
            trailing.padding(.vertical, -11)
        }
        .padding(.horizontal, 20)
    }
}

extension SectionHeader where Trailing == EmptyView {
    init(title: String) { self.title = title; self.trailing = EmptyView() }
}

/// A text action in Ink: quiet ink with a small chevron, never underlined or blue.
struct MoreLabel: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        HStack(spacing: 4) {
            Text(text).font(.oSub)
            Glyph("chevron", size: 13)
        }
        .foregroundStyle(Ink.ink2)
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }
}

/// The quiet line under a name: how much, when, where, who.
struct MetaLine: View {
    let parts: [String]
    var font = Font.oSmall
    var body: some View {
        Text(parts.filter { !$0.isEmpty }.joined(separator: " · "))
            .font(font).foregroundStyle(Ink.ink2).lineLimit(1)
    }
}

/// Connection, drawn as an ink glyph: filled when connected, hollow when not.
struct ConnectionDot: View {
    let connected: Bool
    var size: CGFloat = 8
    var body: some View {
        Circle().fill(connected ? Ink.ink : .clear)
            .overlay(Circle().strokeBorder(Ink.ink, lineWidth: 1.4))
            .frame(width: size, height: size)
    }
}

struct Chevron: View {
    var body: some View {
        Glyph("chevron", size: 16).foregroundStyle(Ink.ink4)
    }
}

/// One of Oikome's own glyphs (the web app's set: 24px grid, 1.75px strokes), tinted like text. What it stands for is
/// said by the words or the label beside it.
struct Glyph: View {
    let name: String
    var size: CGFloat = 20
    init(_ name: String, size: CGFloat = 20) { self.name = name; self.size = size }
    var body: some View {
        Image("Glyphs/\(name)").resizable().renderingMode(.template).scaledToFit().frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// A sheet's close button: the platform's xmark, in ink.
struct CloseButton: View {
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        Button { dismiss() } label: {
            Image(systemName: "xmark").font(.system(size: 15, weight: .semibold)).foregroundStyle(Ink.ink2)
        }
        .accessibilityLabel(t("common.close")).accessibilityIdentifier("close")
    }
}
