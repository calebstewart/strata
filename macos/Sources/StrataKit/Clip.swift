import Foundation

/// Something that was copied.
public nonisolated struct Clip: Identifiable, Sendable {
    public enum Content: Equatable, Sendable {
        case text(String)
        /// The type is the pasteboard's (`public.png`).
        case image(Data, type: String, width: Int, height: Int)
        /// Where they are, never what is in them.
        case files([URL])

        public static func == (a: Content, b: Content) -> Bool {
            switch (a, b) {
            // Swift takes two ways to write an é for equal.
            case (.text(let a), .text(let b)): a == b && a.utf8.elementsEqual(b.utf8)
            case (.image(let a, let aType, _, _), .image(let b, let bType, _, _)):
                aType == bType && a == b
            case (.files(let a), .files(let b)): a == b
            default: false
            }
        }
    }

    public var id: Int
    public var at: Date
    public let content: Content
    /// As an editor counts a text's: a final newline starts no other.
    private let lines: Int

    init(id: Int, at: Date, content: Content) {
        self.id = id
        self.at = at
        self.content = content
        if case .text(let text) = content {
            let breaks = text.utf8.count { $0 == 0x0A }
            lines = max(1, text.utf8.last == 0x0A ? breaks : breaks + 1)
        } else {
            lines = 0
        }
    }

    var bytes: Int {
        switch content {
        case .text(let text): text.utf8.count
        case .image(let data, _, _, _): data.count
        case .files(let urls): urls.reduce(0) { $0 + $1.absoluteString.utf8.count }
        }
    }
}

extension Clip: Equatable {
    /// What an id stands for never changes, and images are large.
    public static func == (a: Clip, b: Clip) -> Bool { a.id == b.id && a.at == b.at }
}

// What the palette says about a clip, as Linux's does (shell/palette/clips.js).
extension Clip {
    static let previewLines = 8
    static let lineLimit = 400
    /// How many bytes of a clip are searched.
    static let searchLimit = 4096

    /// Its one line in the list.
    var label: String {
        switch content {
        case .text(let text):
            Self.start(of: text).split(whereSeparator: \.isNewline).lazy
                .map { $0.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
                .filter { !$0.isEmpty }.prefix(2).joined(separator: " ↵ ")
                .prefix(Self.lineLimit).description
        case .image(_, let type, let width, let height):
            "Image · \(width)×\(height) \(Self.name(ofType: type))"
        case .files(let urls):
            urls.prefix(Self.lineLimit).map(\.lastPathComponent).joined(separator: ", ")
                .prefix(Self.lineLimit).description
        }
    }

    /// What else finds it.
    var search: String {
        switch content {
        case .text(let text): Self.start(of: text)
        case .image: "image picture screenshot"
        case .files(let urls):
            Self.start(
                of: urls.prefix(Self.searchLimit).map { $0.path(percentEncoded: false) }
                    .joined(separator: " "))
        }
    }

    /// Its first `searchLimit` bytes. Control characters are spaces, as each
    /// would be six bytes on the way to the daemon.
    private static func start(of text: String) -> String {
        var bytes = text.utf8.prefix(searchLimit).map { $0 < 0x20 && $0 != 0x0A ? 0x20 : $0 }
        // Not half a character at the end.
        if bytes.count == searchLimit {
            while let last = bytes.last, last & 0xC0 == 0x80 { bytes.removeLast() }
            if let last = bytes.last, last >= 0xC0 { bytes.removeLast() }
        }
        return String(decoding: bytes, as: UTF8.self)
    }

    func hint(now: Date) -> String {
        let age = Self.age(now.timeIntervalSince(at))
        return switch content {
        case .text: lines > 1 ? "\(age) · \(lines) lines" : age
        case .image: "\(age) · \(Self.size(bytes))"
        case .files(let urls): "\(age) · \(Self.count(urls.count, "file"))"
        }
    }

    /// The first lines, a long one cut short.
    var preview: String {
        switch content {
        case .text(let text):
            text.split(
                maxSplits: Self.previewLines, omittingEmptySubsequences: false,
                whereSeparator: \.isNewline
            ).prefix(Self.previewLines).map {
                $0.count > Self.lineLimit ? $0.prefix(Self.lineLimit) + "…" : $0
            }.joined(separator: "\n")
        case .image: ""
        case .files(let urls):
            urls.prefix(Self.previewLines).map {
                ($0.path(percentEncoded: false) as NSString).abbreviatingWithTildeInPath
            }.joined(separator: "\n")
        }
    }

    /// What the preview leaves out, or nothing.
    var more: String {
        let (count, name) =
            switch content {
            case .text: (lines, "line")
            case .image: (0, "")
            case .files(let urls): (urls.count, "file")
            }
        let hidden = count - Self.previewLines
        return hidden > 0 ? "▾ \(Self.count(hidden, "more \(name)"))" : ""
    }

    var info: String {
        switch content {
        case .text: "\(Self.count(lines, "line")) · \(Self.size(bytes))"
        case .image(_, _, let width, let height): "\(width)×\(height) · \(Self.size(bytes))"
        case .files(let urls): Self.count(urls.count, "file")
        }
    }

    private static func count(_ count: Int, _ name: String) -> String {
        "\(count) \(name)\(count == 1 ? "" : "s")"
    }

    private static func name(ofType type: String) -> String {
        type.split(separator: ".").last.map { $0.uppercased() } ?? ""
    }

    private static func age(_ seconds: TimeInterval) -> String {
        switch Int(seconds) {
        case ..<60: "just now"
        case let s where s < 3600: "\(s / 60) min"
        case let s where s < 86400: "\(s / 3600) h"
        case let s: "\(s / 86400) d"
        }
    }

    private static func size(_ bytes: Int) -> String {
        if bytes < 1024 { return "\(bytes) B" }
        if bytes < 1024 * 1024 { return String(format: "%.1f KiB", Double(bytes) / 1024) }
        return String(format: "%.1f MiB", Double(bytes) / 1024 / 1024)
    }
}

/// The clips kept, newest first, within the caps.
struct ClipHistory {
    private(set) var clips: [Clip] = []
    var maxEntries: Int
    var maxTotalBytes: Int
    private var lastID = 0

    init(maxEntries: Int, maxTotalBytes: Int) {
        self.maxEntries = maxEntries
        self.maxTotalBytes = maxTotalBytes
    }

    /// Adds what was copied, or moves it to the top if it is there already.
    @discardableResult
    mutating func add(_ content: Clip.Content, at now: Date) -> Int {
        var clip: Clip
        if let old = clips.firstIndex(where: { $0.content == content }) {
            clip = clips.remove(at: old)
            clip.at = now
        } else {
            lastID += 1
            clip = Clip(id: lastID, at: now, content: content)
        }
        clips.insert(clip, at: 0)
        var total = 0
        // The newest stays, whatever its size.
        clips = clips.enumerated().prefix { at, clip in
            total += clip.bytes
            return at == 0 || (at < maxEntries && total <= maxTotalBytes)
        }.map(\.element)
        return clip.id
    }

    mutating func remove(_ id: Int) { clips.removeAll { $0.id == id } }
    mutating func removeAll() { clips = [] }
}
