// The system widgets of the Mac app. They only show what the app last wrote to `system-widget/` in
// its data folder (src-tauri/src/system_widget.rs): the wording comes from the menu-bar panel, so
// nothing about cars is decided here. How it is built: scripts/mac-widget.mjs. Texts written here are
// in Chinese; macOS looks up the English in Localizable.strings, made from `english` in that script.

import AppIntents
import ImageIO
import SwiftUI
import WidgetKit

struct Car: Decodable, Identifiable {
    let id: String
    let label: String
    let picture: String?
    let soc: Int?
    let range: String
    let locked: Bool?
    let low: Bool
    let line: String
    let tone: String
    /// When it was read, in milliseconds; missing for a car that is no longer read.
    let at: Double?
}

struct Board: Decodable {
    var current: String?
    var cars: [Car] = []
    /// Why there are no cars.
    var note: String?

    /// The sandbox has a home of its own; the app writes to the real one.
    static let folder: URL = {
        let home = String(cString: getpwuid(getuid()).pointee.pw_dir)
        // The id of the widgets is that of the app with one part more.
        let app = (Bundle.main.bundleIdentifier ?? "").split(separator: ".").dropLast().joined(separator: ".")
        return URL(fileURLWithPath: "\(home)/Library/Application Support/\(app)/system-widget")
    }()

    static func load() -> Board {
        let data = try? Data(contentsOf: folder.appendingPathComponent("cars.json"))
        return data.flatMap { try? JSONDecoder().decode(Board.self, from: $0) } ?? Board()
    }

    /// Cars with the same name are told apart by a number.
    var names: [(name: String, car: Car)] {
        cars.enumerated().map { at, car in
            let same = cars[..<at].filter { $0.label == car.label }.count
            return (same == 0 ? car.label : "\(car.label) (\(same + 1))", car)
        }
    }

    func car(_ name: String?) -> Car? {
        names.first { $0.name == name }?.car ?? cars.first { $0.id == current } ?? cars.first
    }
}

// MARK: - Which car

/// The name of a car, and not its id: macOS shows the value itself. An entity with both can be
/// chosen too, but macOS 27 then gives the widget nothing ("not a registered AppEntity identifier").
struct CarNames: DynamicOptionsProvider {
    static let current = String(localized: "跟随当前车辆")

    func results() async throws -> [String] { [Self.current] + Board.load().names.map(\.name) }
    func defaultResult() async -> String? { Self.current }
}

struct CarIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "选择车辆"

    @Parameter(title: "车辆", optionsProvider: CarNames())
    var car: String?
}

// MARK: - When

struct Entry: TimelineEntry {
    let date: Date
    var board = Board()
    var chosen: String?
}

/// Long enough for the slowest usual reading, which is one an hour at night.
private let fresh: TimeInterval = 3 * 3600

private func timeline(_ chosen: String?) -> Timeline<Entry> {
    let board = Board.load()
    let now = Date.now
    // The app asks for a new timeline when something changes. These entries are for when it does
    // not run any more: the widget then says by itself how old the reading is.
    let ends = board.cars.compactMap(\.at).map { Date(timeIntervalSince1970: $0 / 1000 + fresh + 1) }
    let dates = [now] + Set(ends).filter { $0 > now }.sorted()
    return Timeline(
        entries: dates.map { Entry(date: $0, board: board, chosen: chosen) },
        policy: .after(now.addingTimeInterval(1800)))
}

struct OneCarProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> Entry { Entry(date: .now) }
    func snapshot(for intent: CarIntent, in context: Context) async -> Entry {
        Entry(date: .now, board: Board.load(), chosen: intent.car)
    }
    func timeline(for intent: CarIntent, in context: Context) async -> Timeline<Entry> {
        NIOMateWidget.timeline(intent.car)
    }
}

struct AllCarsProvider: TimelineProvider {
    func placeholder(in context: Context) -> Entry { Entry(date: .now) }
    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
        completion(Entry(date: .now, board: Board.load()))
    }
    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        completion(NIOMateWidget.timeline(nil))
    }
}

// MARK: - Looks

extension Car {
    /// The app opens on this car.
    var link: URL {
        let name = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? ""
        return URL(string: "nio-mate://car/\(name)")!
    }

    func readAt(_ now: Date) -> String? {
        guard let at, now.timeIntervalSince1970 - at / 1000 > fresh else { return nil }
        let date = Date(timeIntervalSince1970: at / 1000)
        let day = Calendar.current.isDate(date, inSameDayAs: now)
        return date.formatted(day ? .dateTime.hour().minute() : .dateTime.month(.defaultDigits).day().hour().minute())
    }
}

extension Color {
    static let charge = Color(light: 0x007A77, dark: 0x45CBB8)
    static let warn = Color(light: 0x8F5200, dark: 0xF0B04A)
    static let bad = Color(light: 0xC02F2F, dark: 0xFF8080)

    init(light: Int, dark: Int) {
        self.init(nsColor: NSColor(name: nil) { look in
            let hex = look.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
            let part = { (shift: Int) in CGFloat(hex >> shift & 255) / 255 }
            return NSColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: 1)
        })
    }
}

extension Image {
    /// macOS draws widgets in one color while another app is in front, or always if the user likes.
    /// Without this it fills the outline of the car with that color.
    @ViewBuilder func staysPicture() -> some View {
        if #available(macOS 15.0, *) { widgetAccentedRenderingMode(.fullColor) } else { self }
    }
}

struct Picture: View {
    let car: Car
    let width: CGFloat

    /// Widgets may use little memory, and the picture of a car is 1200 pixels wide.
    private var image: CGImage? {
        guard let name = car.picture,
            let source = CGImageSourceCreateWithURL(Board.folder.appendingPathComponent(name) as CFURL, nil)
        else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: width * 2,
        ] as CFDictionary)
    }

    var body: some View {
        // Also takes the room of a picture that is missing.
        Color.clear.overlay(alignment: .bottom) {
            if let image { Image(decorative: image, scale: 2).resizable().staysPicture().scaledToFit() }
        }
    }
}

struct Lock: View {
    let car: Car
    var body: some View {
        if let locked = car.locked {
            Image(systemName: locked ? "lock.fill" : "lock.open.fill").font(.system(size: 11))
                .foregroundStyle(!locked && car.tone == "warn" ? Color.warn : .secondary)
                .accessibilityLabel(locked ? Text("已上锁") : Text("未上锁"))
        }
    }
}

struct Percent: View {
    let car: Car
    let size: CGFloat
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 1) {
            Text(car.soc.map(String.init) ?? "—").font(.system(size: size, weight: .semibold)).tracking(-size * 0.03)
            Text("%").font(.system(size: size * 0.55, weight: .medium)).foregroundStyle(car.low ? Color.bad : .secondary)
        }
        .foregroundStyle(car.low ? Color.bad : .primary)
    }
}

struct Bar: View {
    let car: Car
    var body: some View {
        Capsule().fill(.primary.opacity(0.15)).frame(height: 5).overlay {
            GeometryReader { room in
                Capsule().fill(car.low ? Color.bad : .charge)
                    .frame(width: room.size.width * CGFloat(min(max(car.soc ?? 0, 0), 100)) / 100)
            }
        }
        .accessibilityHidden(true)
    }
}

struct Line: View {
    let car: Car
    let now: Date
    var body: some View {
        let old = car.readAt(now)
        HStack(spacing: 3) {
            if old != nil {
                Image(systemName: "clock").font(.system(size: 9, weight: .semibold))
            } else if car.tone == "charge" {
                Image(systemName: "bolt.fill").font(.system(size: 9))
            }
            Text(old ?? car.line)
        }
        .font(.system(size: 11, weight: old == nil && car.tone == "warn" ? .semibold : .regular))
        .foregroundStyle(old != nil ? .secondary : car.tone == "warn" ? Color.warn : car.tone == "charge" ? .charge : .secondary)
        .accessibilityLabel(old.map { Text("\($0) 的读数") } ?? Text(car.line))
    }
}

/// One car in a column: the small widget, and each car of the one with all cars.
struct Tile: View {
    let car: Car
    let now: Date
    var big = true

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(car.label).font(.system(size: big ? 13 : 12, weight: .semibold))
                Spacer(minLength: 2)
                Lock(car: car)
            }
            Picture(car: car, width: 140).padding(.vertical, 3)
            HStack(alignment: .firstTextBaseline, spacing: 2) {
                Percent(car: car, size: big ? 30 : 23).fixedSize()
                Spacer(minLength: 2)
                // Three cars leave little room next to 100%.
                Text(car.range).font(.system(size: big ? 14 : 11, weight: .medium)).minimumScaleFactor(0.7)
            }
            Bar(car: car).padding(.top, 3).padding(.bottom, 7)
            Line(car: car, now: now)
        }
    }
}

/// One car in the medium size, like the menu-bar panel.
struct Wide: View {
    let car: Car
    let now: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .bottom, spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(car.label).font(.system(size: 13, weight: .semibold))
                    Spacer(minLength: 0)
                    Percent(car: car, size: 38)
                    Text(car.range).font(.system(size: 15, weight: .semibold))
                }
                .fixedSize(horizontal: true, vertical: false)
                Picture(car: car, width: 200)
            }
            Bar(car: car).padding(.top, 9).padding(.bottom, 8)
            HStack {
                Line(car: car, now: now)
                Spacer()
                Lock(car: car)
            }
        }
    }
}

struct Nothing: View {
    let board: Board
    var body: some View {
        VStack(spacing: 4) {
            Text("NIO Mate").font(.system(size: 13, weight: .semibold))
            (board.note.map { Text($0) } ?? Text("打开应用后显示车况")).font(.system(size: 12)).foregroundStyle(.secondary)
        }
        .multilineTextAlignment(.center)
    }
}

struct OneCar: View {
    @Environment(\.widgetFamily) private var family
    let entry: Entry

    var body: some View {
        Group {
            if let car = entry.board.car(entry.chosen) {
                Group {
                    if family == .systemSmall { Tile(car: car, now: entry.date) } else { Wide(car: car, now: entry.date) }
                }
                .widgetURL(car.link)
            } else {
                Nothing(board: entry.board)
            }
        }
        .lineLimit(1).monospacedDigit()
        .containerBackground(.background, for: .widget)
    }
}

struct AllCars: View {
    let entry: Entry

    var body: some View {
        Group {
            if entry.board.cars.isEmpty {
                Nothing(board: entry.board)
            } else {
                HStack(spacing: 16) {
                    ForEach(entry.board.cars.prefix(3)) { car in
                        Link(destination: car.link) { Tile(car: car, now: entry.date, big: false) }
                    }
                }
            }
        }
        .lineLimit(1).monospacedDigit()
        .containerBackground(.background, for: .widget)
    }
}

// MARK: - The widgets

struct OneCarWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "car", intent: CarIntent.self, provider: OneCarProvider()) { OneCar(entry: $0) }
            .configurationDisplayName("车况")
            .description("电量、续航和车锁。默认跟随当前车辆，也可以固定一辆。")
            .supportedFamilies([.systemSmall, .systemMedium])
    }
}

struct AllCarsWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "cars", provider: AllCarsProvider()) { AllCars(entry: $0) }
            .configurationDisplayName("全部车辆")
            .description("同时看几辆车，最多 3 辆。")
            .supportedFamilies([.systemMedium])
    }
}

@main
struct Widgets: WidgetBundle {
    var body: some Widget {
        OneCarWidget()
        AllCarsWidget()
    }
}
