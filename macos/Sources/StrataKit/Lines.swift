import Foundation

/// Splits what a socket delivers into lines, however it was cut up.
nonisolated struct Lines {
    private var pending = Data()
    /// How much of `pending` is known to hold no newline.
    private var searched = 0

    mutating func add(_ data: Data) -> [Data] {
        pending.append(data)
        var lines: [Data] = []
        var start = pending.startIndex
        while let end = pending[(pending.startIndex + searched)...].firstIndex(of: 0x0A) {
            lines.append(Data(pending[start..<end]))
            start = pending.index(after: end)
            searched = start - pending.startIndex
        }
        pending = Data(pending[start...])
        searched = pending.count
        return lines
    }
}
