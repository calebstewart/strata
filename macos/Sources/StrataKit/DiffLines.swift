import Foundation

/// The lines of a file's diff that a note can be on, in order. A note is
/// followed from one state of the diff to the next by what stayed between
/// them, not by its text alone: another line may say the same.
nonisolated final class DiffLines {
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
    /// and nothing came between them. One of them has to be known for
    /// certain: a line that says the same as others is only known beside it.
    func follow(_ range: ClosedRange<Int>, to other: DiffLines) -> ClosedRange<Int>? {
        if other === self { return range }
        let map = map(to: other)
        guard let known = range.first(where: { isSure(at: $0, map, other) }),
            let place = map[known]
        else { return nil }
        let start = place - (known - range.lowerBound)
        guard start >= 0, start + range.count <= other.lines.count else { return nil }
        for (offset, index) in range.enumerated() {
            let (old, new) = (lines[index], other.lines[start + offset])
            guard map[index] == nil || map[index] == start + offset, old.kind == new.kind, old.text == new.text else {
                return nil
            }
        }
        let now = start...(start + range.count - 1)
        return other.isOneHunk(now) ? now : nil
    }

    /// Lines that stayed together are the same ones if they are this many.
    private static let many = 20

    /// Whether the lines that stayed together around one can be no others:
    /// one of them is there once, or they are many, or go as far as the file
    /// does. A lone brace between lines that changed may be any brace.
    private func isSure(at index: Int, _ map: [Int?], _ other: DiffLines) -> Bool {
        guard let place = map[index] else { return false }
        let shift = place - index
        func stays(_ at: Int) -> Bool { map.indices.contains(at) && map[at] == at + shift }
        var (from, to) = (index, index)
        while to - from + 1 < Self.many, stays(from - 1) { from -= 1 }
        while to - from + 1 < Self.many, stays(to + 1) { to += 1 }
        if to - from + 1 >= Self.many || from == 0 && shift == 0 { return true }
        if to == lines.count - 1, to + shift == other.lines.count - 1 { return true }
        return (from...to).contains {
            counts[keys[$0]] == 1 && other.counts[keys[$0]] == 1 && Self.isTelling([lines[$0]])
        }
    }

    private lazy var counts: [Int: Int] = keys.reduce(into: [:]) { $0[$1, default: 0] += 1 }

    /// What each line says, as a number.
    private lazy var keys: [Int] = lines.map { line in
        var hasher = Hasher()
        hasher.combine(line.kind)
        hasher.combine(line.text)
        return hasher.finalize()
    }

    /// Where the lines are of which that is certain: the same whether the
    /// two are compared from the start or from the end.
    private func map(to other: DiffLines) -> [Int?] {
        if let last, last.to === other { return last.map }
        let (old, new) = (keys, other.keys)
        let down = LineMatch.match(old, new), up = LineMatch.match(old.reversed(), new.reversed())
        var map = down.indices.map { index -> Int? in
            let place = down[index], back = up[old.count - 1 - index]
            return place >= 0 && back >= 0 && place == new.count - 1 - back ? place : nil
        }
        for index in LineMatch.loose(down, old, new) { map[index] = nil }
        last = (other, map)
        return map
    }
}

/// Finds which lines stayed between two states of a text, by a number for
/// what each says.
nonisolated struct LineMatch {
    private let old: UnsafeBufferPointer<Int>
    private let new: UnsafeBufferPointer<Int>
    private var found: [Int]
    /// Steps left: what takes more is left unmatched.
    private var steps = 3_000_000

    /// The most lines that may have come and gone in a part that is compared
    /// line by line.
    private static let most = 400

    /// The place of each old line in the new ones, or -1.
    static func match(_ old: [Int], _ new: [Int]) -> [Int] {
        old.withUnsafeBufferPointer { old in
            new.withUnsafeBufferPointer { new in
                var match = LineMatch(old: old, new: new, found: [Int](repeating: -1, count: old.count))
                match.compare(0..<old.count, 0..<new.count, depth: 0)
                return match.found
            }
        }
    }

    /// The lines beside those that came or went that may as well be among
    /// them: of `a } b }` and `a }`, either brace may have gone.
    static func loose(_ map: [Int], _ old: [Int], _ new: [Int]) -> [Int] {
        var found: [Int] = []
        // What came or went between two that stayed, in `lines`.
        func slide(_ lines: [Int], _ gap: Range<Int>, _ before: Int, _ after: Int, _ place: (Int) -> Int?) {
            guard !gap.isEmpty else { return }
            var step = 1
            while before - step >= 0, let at = place(before - step), at == gap.lowerBound - step,
                lines[at] == lines[gap.upperBound - step]
            {
                found.append(before - step)
                step += 1
            }
            step = 0
            while after + step < map.count, let at = place(after + step), at == gap.upperBound + step,
                lines[at] == lines[gap.lowerBound + step]
            {
                found.append(after + step)
                step += 1
            }
        }
        var (x, y) = (0, 0)
        for index in 0...map.count {
            let to = index < map.count ? map[index] : new.count
            guard to >= 0 else { continue }
            slide(old, x..<index, x, index) { map[$0] >= 0 ? $0 : nil }
            slide(new, y..<to, x, index) { map[$0] >= 0 ? map[$0] : nil }
            (x, y) = (index + 1, to + 1)
        }
        return found
    }

    private init(old: UnsafeBufferPointer<Int>, new: UnsafeBufferPointer<Int>, found: [Int]) {
        (self.old, self.new, self.found) = (old, new, found)
    }

    private mutating func compare(_ a: Range<Int>, _ b: Range<Int>, depth: Int) {
        var (a, b) = (a, b)
        while let x = a.first, let y = b.first, old[x] == new[y] {
            found[x] = y
            (a, b) = (x + 1..<a.upperBound, y + 1..<b.upperBound)
        }
        while let x = a.last, let y = b.last, old[x] == new[y] {
            found[x] = y
            (a, b) = (a.lowerBound..<x, b.lowerBound..<y)
        }
        guard !a.isEmpty, !b.isEmpty, !shortest(a, b), depth < 12 else { return }
        // Too much changed. Lines that are there once in each hold the rest.
        var (x, y) = (a.lowerBound, b.lowerBound)
        let anchors = anchors(a, b)
        guard !anchors.isEmpty else { return }
        for (from, to) in anchors {
            // Taken already, from the anchor before.
            guard from >= x, to >= y else { continue }
            compare(x..<from, y..<to, depth: depth + 1)
            (x, y) = (from, to)
            while x < a.upperBound, y < b.upperBound, old[x] == new[y] {
                found[x] = y
                (x, y) = (x + 1, y + 1)
            }
        }
        compare(x..<a.upperBound, y..<b.upperBound, depth: depth + 1)
    }

    /// The fewest lines that came and went (Myers), unless they are too many.
    private mutating func shortest(_ a: Range<Int>, _ b: Range<Int>) -> Bool {
        let (n, m) = (a.count, b.count)
        guard abs(n - m) <= Self.most else { return false }
        // Few lines can all be compared.
        let most = min(n + m, n + m > 3000 ? Self.most : 1000)
        // How far each diagonal goes, from -most - 1.
        var reach = [Int32](repeating: 0, count: 2 * most + 3)
        let zero = most + 1
        var trace: [[Int32]] = []
        for d in 0...most {
            trace.append(Array(reach[(zero - d - 1)...(zero + d + 1)]))
            for k in stride(from: -d, through: d, by: 2) {
                let isDown = k == -d || k != d && reach[zero + k - 1] < reach[zero + k + 1]
                var x = Int(isDown ? reach[zero + k + 1] : reach[zero + k - 1] + 1)
                let begin = x
                while x < n, x - k < m, x - k >= 0, old[a.lowerBound + x] == new[b.lowerBound + x - k] { x += 1 }
                steps -= x - begin + 1
                reach[zero + k] = Int32(x)
                if x >= n, x - k >= m {
                    walk(back: trace, from: a.lowerBound, b.lowerBound, n, m)
                    return true
                }
            }
            if steps < 0 { return false }
        }
        return false
    }

    private mutating func walk(back trace: [[Int32]], from a: Int, _ b: Int, _ n: Int, _ m: Int) {
        var (x, y) = (n, m)
        for d in stride(from: trace.count - 1, through: 0, by: -1) {
            let reach = trace[d]
            let k = x - y
            // `reach` begins at the diagonal -d - 1.
            func at(_ k: Int) -> Int { Int(reach[k + d + 1]) }
            let from = d == 0 ? 0 : k == -d || k != d && at(k - 1) < at(k + 1) ? k + 1 : k - 1
            let (oldX, oldY) = d == 0 ? (0, 0) : (at(from), at(from) - from)
            while x > oldX, y > oldY {
                (x, y) = (x - 1, y - 1)
                found[a + x] = b + y
            }
            (x, y) = (oldX, oldY)
        }
    }

    /// The most lines, in the same order in both, that are there once in each.
    private func anchors(_ a: Range<Int>, _ b: Range<Int>) -> [(Int, Int)] {
        func once(_ lines: UnsafeBufferPointer<Int>, _ range: Range<Int>) -> [Int: Int] {
            var places: [Int: Int] = [:]
            places.reserveCapacity(range.count)
            for index in range { places[lines[index]] = places[lines[index]] == nil ? index : -1 }
            return places
        }
        let (before, after) = (once(old, a), once(new, b))
        var pairs: [(from: Int, to: Int, last: Int)] = []
        // The pair that ends the best row of each length.
        var ends: [Int] = []
        for from in a {
            guard before[old[from]] == from, let to = after[old[from]], to >= 0 else { continue }
            var (low, high) = (0, ends.count)
            while low < high {
                let middle = (low + high) / 2
                if pairs[ends[middle]].to < to { low = middle + 1 } else { high = middle }
            }
            pairs.append((from, to, low > 0 ? ends[low - 1] : -1))
            if low == ends.count { ends.append(pairs.count - 1) } else { ends[low] = pairs.count - 1 }
        }
        var row: [(Int, Int)] = []
        var at = ends.last ?? -1
        while at >= 0 {
            row.append((pairs[at].from, pairs[at].to))
            at = pairs[at].last
        }
        return row.reversed()
    }
}
