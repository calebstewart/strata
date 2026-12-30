import Foundation

/// The lines of a file's diff that a note can be on, in order. A note is
/// followed from one state of the diff to the next by what stayed between
/// them, not by its text alone: another line may say the same.
final class DiffLines {
    let lines: [Diff.Line]
    /// Which hunk each is in.
    let hunks: [Int]
    /// Where each went in the diff asked about last.
    private var last: (to: DiffLines, map: [Int?])?

    init(_ file: Diff.File?) {
        var lines: [Diff.Line] = []
        var hunks: [Int] = []
        for (index, hunk) in (file?.hunks ?? []).enumerated() {
            for line in hunk.lines where Self.isLine(line) {
                lines.append(line)
                hunks.append(index)
            }
        }
        (self.lines, self.hunks) = (lines, hunks)
    }

    static func isLine(_ line: Diff.Line) -> Bool { ["context", "added", "removed"].contains(line.kind) }

    private func isOneHunk(_ range: ClosedRange<Int>) -> Bool { hunks[range.lowerBound] == hunks[range.upperBound] }

    /// Where the lines of a note are that was not followed until now. Those
    /// with its numbers are its own. Others may only say the same, so they
    /// must say something, and nothing else in the file the same.
    func find(_ want: [Diff.Line], more: Int = 0) -> ClosedRange<Int>? {
        guard let first = want.first, lines.count >= want.count else { return nil }
        var found: [Int] = []
        for start in 0...(lines.count - want.count) {
            guard Self.isSame(lines[start], first), hunks[start] == hunks[start + want.count - 1],
                want.indices.dropFirst().allSatisfy({ Self.isSame(lines[start + $0], want[$0]) })
            else { continue }
            if lines[start].old == first.old, lines[start].new == first.new {
                found = [start]
                break
            }
            found.append(start)
        }
        guard found.count == 1, let start = found.first else { return nil }
        let isExact = lines[start].old == first.old && lines[start].new == first.new
        guard isExact || Self.isTelling(want) else { return nil }
        var end = start + want.count - 1
        let last = min(lines.count - 1, end + max(0, more))
        while end < last, hunks[end + 1] == hunks[start] { end += 1 }
        return start...end
    }

    /// The kind and the text, as far as a note keeps it.
    private static func isSame(_ line: Diff.Line, _ wanted: Diff.Line) -> Bool {
        line.kind == wanted.kind && (line.text == wanted.text || ReviewNote.cut(line.text) == wanted.text)
    }

    private static func isTelling(_ lines: [Diff.Line]) -> Bool {
        var seen = 0
        for line in lines {
            for scalar in line.text.unicodeScalars where scalar.properties.isAlphabetic {
                seen += 1
                if seen > 3 { return true }
            }
        }
        return false
    }

    /// Where lines of this diff are in a later one, if all of them stayed
    /// and nothing came between them.
    func follow(_ range: ClosedRange<Int>, to other: DiffLines) -> ClosedRange<Int>? {
        if other === self { return range }
        let map = map(to: other)
        guard let start = map[range.lowerBound] else { return nil }
        for (offset, index) in range.enumerated() where map[index] != start + offset { return nil }
        let now = start...(start + range.count - 1)
        return other.isOneHunk(now) ? now : nil
    }

    /// Comparing more than this many changed lines takes too long.
    private static let most = 1500

    private func map(to other: DiffLines) -> [Int?] {
        if let last, last.to === other { return last.map }
        let (old, new) = (lines, other.lines)
        func isSame(_ a: Diff.Line, _ b: Diff.Line) -> Bool { a.kind == b.kind && a.text == b.text }
        var map = [Int?](repeating: nil, count: old.count)
        var start = 0
        while start < min(old.count, new.count), isSame(old[start], new[start]) {
            map[start] = start
            start += 1
        }
        var (oldEnd, newEnd) = (old.count, new.count)
        while oldEnd > start, newEnd > start, isSame(old[oldEnd - 1], new[newEnd - 1]) {
            oldEnd -= 1
            newEnd -= 1
            map[oldEnd] = newEnd
        }
        // Between them, by a number for each text.
        var numbers: [String: Int] = [:]
        func number(_ line: Diff.Line) -> Int {
            let key = line.kind + "\n" + line.text
            if let known = numbers[key] { return known }
            numbers[key] = numbers.count
            return numbers.count - 1
        }
        let before = old[start..<oldEnd].map(number), after = new[start..<newEnd].map(number)
        if before.count <= Self.most, after.count <= Self.most {
            let changes = after.difference(from: before)
            var gone = Set<Int>(), come = Set<Int>()
            for change in changes {
                switch change {
                case .remove(let offset, _, _): gone.insert(offset)
                case .insert(let offset, _, _): come.insert(offset)
                }
            }
            let stayed = after.indices.lazy.filter { !come.contains($0) }
            for (from, to) in zip(before.indices.lazy.filter({ !gone.contains($0) }), stayed) {
                map[start + from] = start + to
            }
        } else {
            // Those that are there once in each.
            func once(_ all: [Int]) -> [Int: Int] {
                var places: [Int: Int] = [:]
                var twice = Set<Int>()
                for (index, number) in all.enumerated() {
                    if places.updateValue(index, forKey: number) != nil { twice.insert(number) }
                }
                return places.filter { !twice.contains($0.key) }
            }
            let places = once(after)
            for (number, from) in once(before) {
                if let to = places[number] { map[start + from] = start + to }
            }
        }
        last = (other, map)
        return map
    }
}
