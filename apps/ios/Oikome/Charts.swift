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

import Charts
import SwiftUI

/// What a chart the owner put on Home groups by and totals, as far as a tile needs to know (`ChartSpec` in
/// `crates/oikome-api/src/types.rs`).
struct ChartShape: Decodable {
    struct Time: Decodable { var grain: String }
    struct Column: Decodable { var column: String }
    struct Metric: Decodable {
        var aggregate: String
        var show: String?
    }
    /// `column`, `bar`, `line`, `area`, `pie`, `treemap`, `funnel` or `table`.
    var chart: String
    var time: Time?
    var dimensions: [Column]?
    var pivots: [Column]?
    var metrics: [Metric]?

    /// Whether its totals can be added up: over pivots, and over a period that is not over yet.
    var adds: Bool { ["sum", "count"].contains(metrics?.first?.aggregate ?? "") }
    /// Whether a number and its shape say it: one total along one axis.
    var isTile: Bool {
        guard chart != "table", let metric = metrics?.first, metric.show == nil else { return false }
        return (dimensions ?? []).count + (time == nil ? 0 : 1) <= 1 && (adds || (pivots ?? []).isEmpty)
    }

    init?(_ chart: HomeChart) {
        guard let read = try? JSONDecoder().decode(ChartShape.self, from: Data(chart.config.utf8)) else { return nil }
        self = read
    }
}

/// What home works out for a chart: a total for each series in each group.
struct ChartResult: Decodable {
    struct Series: Decodable { var metric: Int }
    struct Group: Decodable {
        var keys: [String?]
        var values: [Double?]
    }
    var series: [Series]
    var groups: [Group]
}

/// A chart's totals: over time the oldest first, otherwise the largest first.
struct ChartTotals {
    struct Total: Identifiable {
        var id: Int
        var key: String?
        var period: Period?
        var value: Double
    }
    let chart: ChartShape
    let all: [Total]

    init?(_ result: ChartResult, _ chart: ChartShape) {
        let first = result.series.indices.filter { result.series[$0].metric == 0 }
        var totals = result.groups.compactMap { group -> (key: String?, value: Double)? in
            let found = first.compactMap { $0 < group.values.count ? group.values[$0] : nil }
            return found.isEmpty ? nil : (group.keys.first ?? nil, found.reduce(0, +))
        }
        if chart.time == nil { totals.sort { $0.value > $1.value } }
        guard !totals.isEmpty else { return nil }
        self.chart = chart
        all = totals.enumerated().map { index, total in
            Total(id: index, key: total.key, period: chart.time.flatMap { Period(total.key ?? "", $0.grain) }, value: total.value)
        }
    }

    /// The one a number says by itself: the newest period's, or the largest group's.
    var leading: Int { chart.time == nil ? 0 : all.count - 1 }

    /// The period a moment falls in, or the nearest with a total.
    func nearest(to moment: Date) -> Int? {
        func distance(_ total: Total) -> TimeInterval {
            guard let period = total.period else { return .infinity }
            return max(period.start.timeIntervalSince(moment), moment.timeIntervalSince(period.end), 0)
        }
        return all.min { distance($0) < distance($1) }?.id
    }

    /// Which group a total is of and, over time, how it compares with the one before.
    func note(_ index: Int, now: Date = .now, short: Bool = false) -> String {
        let total = all[index]
        guard let time = chart.time else { return chart.dimensions?.isEmpty == false ? total.key ?? t("explorer.blank") : "" }
        guard let period = total.period else { return total.key ?? "" }
        if chart.adds && period.end > now { return t("ios.soFar", period.name) }
        guard index > 0, let before = all[index - 1].period, before.end == period.start, all[index - 1].value != 0 else { return period.name }
        let earlier = all[index - 1].value, change = (total.value - earlier) / abs(earlier)
        let share = change.formatted(.percent.precision(.fractionLength(0...(abs(change) < 0.1 ? 1 : 0))).sign(strategy: .always(includingZero: false)))
        return short ? period.name + "\n" + share : t("ios.chartChange", period.name, share, t("explorer.earlier.previous.\(time.grain)"))
    }
}

/// A total in full or, where there is little room, up to eight characters, else shortened as this iPhone shortens numbers.
func figure(_ value: Double, short: Bool = false) -> String {
    let full = value.formatted(.number.precision(.fractionLength(0...(abs(value) < 1000 ? 2 : 0))))
    return !short || full.count <= 8 ? full : value.formatted(.number.notation(.compactName).precision(.significantDigits(1...4)))
}

extension HomeChart {
    func totals(_ shape: ChartShape) async throws -> ChartTotals? {
        let spec = JSON(try? JSONSerialization.jsonObject(with: Data(config.utf8)))
        let request = ["space": JSON(space), "table": JSON(table), "spec": spec]
        return ChartTotals(try await Core.call("analysis_chart", request, as: ChartResult.self), shape)
    }
}

extension ChartShape {
    enum Drawing { case bars, line }
    var draws: Drawing { ["line", "area"].contains(chart) ? .line : .bars }
}

/// A period of a chart's time, from its key as home writes it: "2026", "2026Q3", "2026-10", "2026-W40", "2026-10-05".
/// Nil for one shorter than a day.
struct Period {
    var start: Date
    /// When the next one starts.
    var end: Date
    var name: String
    var middle: Date { start.addingTimeInterval(end.timeIntervalSince(start) / 2) }

    init?(_ key: String, _ grain: String) {
        // Weeks start on Monday, as home counts them.
        var calendar = Calendar(identifier: .iso8601)
        calendar.timeZone = .current
        let parts = key.split { !$0.isNumber }.compactMap { Int($0) }
        guard let year = parts.first else { return nil }
        let part = parts.count > 1 ? parts[1] : 1
        let (first, length): (DateComponents, DateComponents)
        switch grain {
        case "year": (first, length) = (.init(year: year, month: 1), .init(year: 1))
        case "quarter": (first, length) = (.init(year: year, month: part * 3 - 2), .init(month: 3))
        case "month": (first, length) = (.init(year: year, month: part), .init(month: 1))
        case "week": (first, length) = (.init(weekday: 2, weekOfYear: part, yearForWeekOfYear: year), .init(day: 7))
        case "day" where parts.count > 2: (first, length) = (.init(year: year, month: part, day: parts[2]), .init(day: 1))
        default: return nil
        }
        guard let start = calendar.date(from: first), let end = calendar.date(byAdding: length, to: start) else { return nil }
        self.start = start; self.end = end
        let thisYear = calendar.component(.year, from: .now) == year
        name = switch grain {
        case "year": start.formatted(.dateTime.year())
        case "quarter": start.formatted(.dateTime.year().quarter())
        case "month": thisYear ? start.formatted(.dateTime.month(.abbreviated)) : start.formatted(.dateTime.year().month(.abbreviated))
        case "week":
            thisYear ? (start..<end.addingTimeInterval(-1)).formatted(.interval.month(.abbreviated).day())
                : (start..<end.addingTimeInterval(-1)).formatted(.interval.year().month(.abbreviated).day())
        default: Dates.dated(start)
        }
    }
}

/// A chart on Home as its newest number: what it is, what it came to, how that compares, and the shape of the rest.
/// The whole chart is one tap away.
struct ChartTile: View {
    let chart: HomeChart
    let shape: ChartShape
    @Environment(Store.self) private var store
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var totals: ChartTotals?
    @State private var failed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(chart.name).font(.oLabel).foregroundStyle(Ink.ink).lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
            Text(totals.map { figure($0.all[$0.leading].value, short: true) } ?? " ").font(.oCover).tracking(-0.6).foregroundStyle(Ink.ink)
                .lineLimit(1).minimumScaleFactor(0.7).padding(.top, 4)
            ViewThatFits(in: .horizontal) {
                ForEach([false, true], id: \.self) { short in
                    Text(totals.map { $0.note($0.leading, short: short) } ?? (failed ? t("skills.problem", "unreadable") : "")).font(.oSmall).foregroundStyle(Ink.ink2)
                        .lineLimit(typeSize.isAccessibilitySize ? 4 : 2, reservesSpace: true)
                }
            }
            .padding(.top, 2)
            ZStack {
                if let totals {
                    // A year of weeks, or of months.
                    let shown = shape.time == nil ? totals.all.prefix(12) : totals.all.suffix(shape.draws == .line ? 52 : 12)
                    Trend(values: shown.map(\.value), chosen: shape.time == nil ? 0 : shown.count - 1, line: shape.draws == .line)
                }
            }
            .frame(height: 48).padding(.top, 12)
        }
        .padding(16).frame(maxWidth: .infinity, alignment: .leading)
        .inkCard()
        .accessibilityElement(children: .combine)
        .task(id: store.syncedAt) {
            do { totals = try await chart.totals(shape); failed = false } catch { failed = true }
        }
    }
}

/// A chart on its own page: its newest number and how that compares, the chart, and the files it is made of. Over time
/// the app draws it, and a finger on it reads any period; by groups it is the one the computer draws.
struct ChartScreen: View {
    let id: String
    let chart: HomeChart
    let shape: ChartShape
    @Environment(Store.self) private var store
    @State private var totals: ChartTotals?
    @State private var files: [FileItem] = []
    @State private var failure: Failure?
    /// Where on the chart a finger is.
    @State private var touched: Date?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 32) {
                if let totals {
                    let read = touched.flatMap(totals.nearest) ?? totals.leading
                    VStack(alignment: .leading, spacing: 4) {
                        Text(figure(totals.all[read].value)).font(.oDisplay).tracking(-0.7).foregroundStyle(Ink.ink).lineLimit(1).minimumScaleFactor(0.6)
                        Text(totals.note(read)).font(.oSub).foregroundStyle(Ink.ink2).lineLimit(2, reservesSpace: shape.time != nil)
                    }
                    .padding(.horizontal, 20)
                    .accessibilityElement(children: .combine)
                    if shape.time != nil { TimeChart(totals: totals, read: read, touched: $touched) }
                }
                if totals == nil { Unreachable(failure: failure) }
                if shape.time == nil, totals != nil { WebCard(card: id, full: true, scrolls: false).frame(height: 360) }
                if !files.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        SectionHeader(title: t("ios.filesUsed"))
                        CardList(items: files) { file in
                            NavigationLink(value: route(chart.space, file)) { FileRow(space: chart.space, file: file) }.buttonStyle(CardPress())
                        }
                    }
                }
            }
            .padding(.top, 8).padding(.bottom, 32)
        }
        .background(Ink.paper)
        .navigationTitle(chart.name).navigationBarTitleDisplayMode(.inline)
        .task(id: store.syncedAt) {
            do { totals = try await chart.totals(shape) } catch { failure = error as? Failure }
        }
        .task {
            let made = await store.madeTables(chart.space).first { $0.name == chart.table }
            for path in made?.files.prefix(3) ?? [] {
                if let file = try? await readFile(chart.space, path) { files.append(file) }
            }
        }
    }
}

/// Totals over time on the paper itself: columns from zero, or a line over its own range; the one being read in ink.
private struct TimeChart: View {
    let totals: ChartTotals
    let read: Int
    @Binding var touched: Date?
    private var line: Bool { totals.chart.draws == .line }

    var body: some View {
        Chart(totals.all) { total in
            if let period = total.period {
                if line {
                    LineMark(x: .value("", period.middle), y: .value(period.name, total.value))
                        .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round)).foregroundStyle(Ink.ink)
                    if total.id == read {
                        RuleMark(x: .value("", period.middle)).lineStyle(StrokeStyle(lineWidth: 1)).foregroundStyle(touched == nil ? .clear : Ink.ink4)
                        PointMark(x: .value("", period.middle), y: .value(period.name, total.value)).symbolSize(80).foregroundStyle(Ink.ink)
                    }
                } else {
                    BarMark(x: .value("", period.start, unit: unit), y: .value(period.name, total.value), width: .ratio(0.7))
                        .cornerRadius(3).foregroundStyle(total.id == read ? Ink.ink : Ink.ink4)
                }
            }
        }
        .chartXSelection(value: $touched)
        .chartYScale(domain: range)
        .chartYAxis {
            AxisMarks(position: .trailing, values: .automatic(desiredCount: 3)) { mark in
                AxisGridLine().foregroundStyle(Ink.line)
                // The line columns stand on needs no figure.
                if line || mark.as(Double.self) != 0 {
                    AxisValueLabel(format: FloatingPointFormatStyle<Double>.number.precision(.significantDigits(1...3))
                        .notation(range.upperBound < 10_000 ? .automatic : .compactName))
                        .font(.oSmall).foregroundStyle(Ink.ink2)
                }
            }
        }
        // Room for the newest column's label, which is wider than the column.
        .chartXScale(range: .plotDimension(startPadding: 0, endPadding: line ? 0 : 8))
        .chartXAxis {
            if line {
                AxisMarks(preset: .aligned, values: .automatic(desiredCount: 4)) { label }
            } else {
                // Centered under their own columns, the newest among them.
                AxisMarks(values: stride(from: totals.all.count - 1, through: 0, by: -(totals.all.count + 3) / 4).compactMap { totals.all[$0].period?.start }) { label }
            }
        }
        .frame(height: 300)
        .padding(.horizontal, 20)
        .sensoryFeedback(.selection, trigger: read)
    }

    private var label: some AxisMark {
        let days = (totals.all.last?.period?.end ?? .now).timeIntervalSince(totals.all.first?.period?.start ?? .now) / 86_400
        return AxisValueLabel(format: days > 1000 ? .dateTime.year() : days > 62 ? .dateTime.month(.abbreviated) : .dateTime.month(.abbreviated).day())
            .font(.oSmall).foregroundStyle(Ink.ink2)
    }

    private var range: ClosedRange<Double> {
        let values = totals.all.map(\.value), low = values.min() ?? 0, high = values.max() ?? 0
        let air = line ? (high - low) * 0.08 : 0
        let bottom = (line ? low : min(low, 0)) - air, top = (line ? high : max(high, 0)) + air
        return bottom...(top > bottom ? top : bottom + 1)
    }

    private var unit: Calendar.Component {
        switch totals.chart.time?.grain {
        case "year": .year
        case "quarter": .quarter
        case "month": .month
        case "week": .weekOfYear
        default: .day
        }
    }
}

/// A row of totals as a shape without axes: columns up from zero, or a line over its own range; the one the number
/// names in ink, the rest in grey.
struct Trend: View {
    let values: [Double]
    let chosen: Int
    let line: Bool

    var body: some View {
        Canvas { context, size in
            guard let high = values.max(), let low = values.min() else { return }
            if line {
                let dot: CGFloat = 4
                let step = (size.width - 2 * dot) / CGFloat(max(values.count - 1, 1))
                let points = values.enumerated().map { index, value in
                    CGPoint(x: dot + step * CGFloat(index),
                            y: dot + (size.height - 2 * dot) * CGFloat(high > low ? (high - value) / (high - low) : 0.5))
                }
                context.stroke(Path { $0.addLines(points) }, with: .color(Ink.ink4), style: .init(lineWidth: 2, lineCap: .round, lineJoin: .round))
                let end = points[chosen]
                context.fill(Path(ellipseIn: CGRect(x: end.x - dot, y: end.y - dot, width: 2 * dot, height: 2 * dot)), with: .color(Ink.ink))
            } else {
                let top = max(high, 0), bottom = min(low, 0), range = top > bottom ? top - bottom : 1
                let step = min(size.width / CGFloat(values.count), 28)
                for (index, value) in values.enumerated() {
                    let from = size.height * CGFloat((top - max(value, 0)) / range), to = size.height * CGFloat((top - min(value, 0)) / range)
                    let column = CGRect(x: step * CGFloat(index), y: from, width: step - 3, height: max(to - from, 1))
                    context.fill(Path(roundedRect: column, cornerRadius: min(2, column.height / 2)), with: .color(index == chosen ? Ink.ink : Ink.ink4))
                }
            }
        }
        .accessibilityHidden(true)
    }
}
