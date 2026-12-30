import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// A file the daemon holds for a prompt (docs/protocol.md, "Attachments").
public nonisolated struct Staged: Decodable, Equatable, Sendable {
    nonisolated struct Pixels: Decodable, Equatable, Sendable {
        var width: Int
        var height: Int
    }

    var id: String?
    var name: String?
    /// `image`, `text` (its contents go) or `file` (its path goes).
    var kind: String?
    var bytes: Double?
    /// A copy to draw small.
    var preview: String?
    /// Too big an image to send: the user chooses what to do with it.
    var oversize: Bool?
    var pixels: Pixels?
    /// Its size before it was scaled down.
    var scaledFrom: Pixels?
    /// The same, of one that is queued.
    var scaled: Bool?

    var isTooBig: Bool { oversize ?? false }
}

extension UnsentPrompt {
    private enum Keys: CodingKey { case uuid, text, truncated, attachments, lost, name }

    /// One this version cannot read is lost, by its name.
    private nonisolated struct Kept: Decodable {
        var staged: Staged?
        var name: String?

        init(from decoder: any Decoder) throws {
            do {
                staged = try Staged(from: decoder)
            } catch {
                log("cannot read an attachment that came back: \(error)")
                name = (try? decoder.container(keyedBy: Keys.self).decode(String.self, forKey: .name)) ?? "A file"
            }
        }
    }

    /// The daemon gives a prompt back once: whatever of it can be read is
    /// kept.
    public nonisolated init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        uuid = try? c.decode(String.self, forKey: .uuid)
        text = try? c.decode(String.self, forKey: .text)
        truncated = try? c.decode(Bool.self, forKey: .truncated)
        let kept = (try? c.decode([Kept].self, forKey: .attachments)) ?? []
        attachments = kept.compactMap(\.staged)
        lost = ((try? c.decode([String].self, forKey: .lost)) ?? []) + kept.compactMap(\.name)
    }
}

/// What to do with an image that is too big.
public enum Fit: String, Sendable { case scaled, path }

public protocol AttachmentBackend: AnyObject {
    func attach(_ path: String) async throws -> Staged
    func fit(_ attachment: String, _ fit: Fit) async throws -> Staged
    func unstage(_ attachment: String) async throws
}

extension Daemon: AttachmentBackend {
    private nonisolated struct Held: Decodable, Sendable { var attachment: Staged }

    public func attach(_ path: String) async throws -> Staged {
        try await call("agent.attachment.add", ["path": path], returning: Held.self).attachment
    }

    public func fit(_ attachment: String, _ fit: Fit) async throws -> Staged {
        try await call(
            "agent.attachment.fit", ["id": attachment, "as": fit.rawValue], returning: Held.self
        ).attachment
    }

    public func unstage(_ attachment: String) async throws {
        try await run("agent.attachment.remove", ["id": attachment])
    }
}

/// An attachment above the reply box.
struct Chip: Equatable, Identifiable {
    var staged: Staged
    var isFitting = false

    var id: String { staged.id ?? "" }

    /// `1.8 MiB · scaled to 1568×980`
    static func details(_ staged: Staged, isFitting: Bool = false) -> String {
        let bytes = staged.bytes ?? 0
        let size =
            bytes >= 1024 * 1024
            ? String(format: "%.1f MiB", bytes / (1024 * 1024))
            : bytes >= 1024 ? "\(Int((bytes / 1024).rounded(.up))) KiB" : "\(Int(bytes)) B"
        let what: String? =
            if staged.isTooBig {
                isFitting ? "scaling…" : "too big"
            } else if staged.kind == "image" {
                staged.scaledFrom == nil && staged.scaled != true
                    ? nil : staged.pixels.map { "scaled to \($0.width)×\($0.height)" } ?? "scaled"
            } else {
                staged.kind == "text" ? "contents" : "path"
            }
        return what.map { size + " · " + $0 } ?? size
    }
}

/// An image with no file of its own, which the daemon reads from one.
nonisolated enum PastedImage {
    private static let types: [(NSPasteboard.PasteboardType, String)] = [
        (.png, "png"), (.init(UTType.jpeg.identifier), "jpg"), (.init(UTType.gif.identifier), "gif"),
        (.init(UTType.webP.identifier), "webp"), (.tiff, "tiff"), (.init(UTType.heic.identifier), "heic"),
    ]

    /// The board's image, when it offers no text.
    static func read(_ board: NSPasteboard) -> (Data, String)? {
        let held = board.types ?? []
        guard !held.contains(.string) else { return nil }
        for (type, name) in types where held.contains(type) {
            if let data = board.data(forType: type) { return (data, name) }
        }
        return nil
    }

    /// Of what is copied in the Finder, not folders.
    static func files(_ board: NSPasteboard) -> [URL] {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        let urls = board.readObjects(forClasses: [NSURL.self], options: options) as? [URL] ?? []
        // The Finder names files by number.
        return urls.map { ($0 as NSURL).filePathURL ?? $0 }.filter { !$0.hasDirectoryPath }
    }

    /// Claude takes no TIFF or HEIC: those go as PNG.
    static func save(_ data: Data, _ type: String) throws -> URL {
        var data = data, type = type
        if ["tiff", "heic"].contains(type) {
            guard let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]) else {
                throw CallError(message: "The clipboard's image cannot be read.")
            }
            (data, type) = (png, "png")
        }
        let folder = FileManager.default.temporaryDirectory
            .appending(path: "strata-pasted/" + UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let file = folder.appending(path: "Pasted image." + type)
        try data.write(to: file)
        return file
    }

    /// With the folder made for it.
    static func delete(_ file: URL) {
        try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
    }
}

// MARK: The model's part

extension AgentModel {
    var chips: [Chip] { attached[selected] ?? [] }

    /// Files can be attached: the reply box takes a prompt.
    var takesFiles: Bool { !isReadOnly && review == nil && (selected == .new || agent != nil) }

    func attach(_ files: [URL]) {
        guard takesFiles else { return }
        let tab = selected
        say(nil, on: tab)
        for file in files {
            guard file.isFileURL else {
                say("Only files can be attached.", on: tab)
                continue
            }
            stage(on: tab) { file }
        }
        onFocus()
    }

    func attach(image data: Data, type: String) {
        guard takesFiles else { return }
        say(nil, on: selected)
        stage(on: selected, isOurs: true) {
            try await Task.detached { try PastedImage.save(data, type) }.value
        }
    }

    private func stage(
        on tab: Tab, isOurs: Bool = false, _ file: @escaping @MainActor () async throws -> URL
    ) {
        staging[tab, default: 0] += 1
        Task {
            defer { staging[tab] = staging[tab].flatMap { $0 > 1 ? $0 - 1 : nil } }
            do {
                let file = try await file()
                var keeps = false
                defer { if isOurs, !keeps { PastedImage.delete(file) } }
                let staged = try await backend.attach(file.path)
                add(staged, to: tab)
                // One that may go as its path is read from there later.
                if isOurs, let id = staged.id, staged.isTooBig || staged.kind == "file",
                    attached[tab]?.contains(where: { $0.id == id }) == true
                {
                    keeps = true
                    pasted[id] = file
                }
            } catch {
                say(StrataKit.text(of: error), on: tab)
            }
        }
    }

    func add(_ staged: Staged, to tab: Tab) {
        guard isThere(tab), staged.id != nil, !(attached[tab] ?? []).contains(where: { $0.id == staged.id })
        else { return }
        attached[tab, default: []].append(Chip(staged: staged))
        if staged.isTooBig { say(Self.tooBig(staged), on: tab) }
    }

    private func isThere(_ tab: Tab) -> Bool {
        tab == .new || tab == .intake || sessions.contains { $0.id.map(Tab.agent) == tab }
    }

    static func tooBig(_ staged: Staged) -> String {
        "\(staged.name ?? "An image") is over 3.75 MiB: scale it down (Cmd+Shift+S), send it as a path, "
            + "or remove it"
    }

    /// Why nothing goes yet.
    var waitsForFiles: String? {
        if staging[selected] != nil { return "A file is still being attached." }
        guard let chip = chips.first(where: { $0.staged.isTooBig }) else { return nil }
        return chip.isFitting
            ? "\(chip.staged.name ?? "An image") is being scaled down: send once it is done."
            : Self.tooBig(chip.staged)
    }

    /// Not while they are being sent: the agent host may not have read them.
    func remove(_ chip: Chip) {
        guard !sending.contains(selected) else { return }
        detach([chip.id], from: selected)
        dropCopies(of: [chip.id])
        say(nil, on: selected)
        Task { try? await backend.unstage(chip.id) }
    }

    /// Deletes our copies of pasted images that nothing will read again.
    func dropCopies(of ids: [String]) {
        for id in ids { pasted.removeValue(forKey: id).map(PastedImage.delete) }
    }

    func detach(_ ids: [String], from tab: Tab) {
        guard !ids.isEmpty, let chips = attached[tab] else { return }
        let left = chips.filter { !ids.contains($0.id) }
        attached[tab] = left.isEmpty ? nil : left
    }

    func fit(_ chip: Chip, _ how: Fit) {
        let tab = selected
        Task { await fit(chip.id, how, on: tab) }
    }

    /// One after another: a large one takes much memory.
    func scaleAll() {
        let tab = selected
        let ids = chips.filter { $0.staged.isTooBig && !$0.isFitting }.map(\.id)
        guard !ids.isEmpty else { return }
        Task { for id in ids { await fit(id, .scaled, on: tab) } }
    }

    private func fit(_ id: String, _ how: Fit, on tab: Tab) async {
        func change(_ change: (inout Chip) -> Void) {
            guard let index = attached[tab]?.firstIndex(where: { $0.id == id }) else { return }
            change(&attached[tab]![index])
        }
        guard let chip = attached[tab]?.first(where: { $0.id == id }), chip.staged.isTooBig,
            !chip.isFitting
        else { return }
        change { $0.isFitting = true }
        do {
            let staged = try await backend.fit(id, how)
            change { $0 = Chip(staged: staged) }
            if how == .scaled { dropCopies(of: [id]) }
            say(nil, on: tab)
        } catch {
            let why = StrataKit.text(of: error)
            // No longer held: left there, it would hold back every prompt.
            if why.contains(" is gone") {
                detach([id], from: tab)
                dropCopies(of: [id])
            } else {
                change { $0.isFitting = false }
            }
            say(why, on: tab)
        }
    }
}

// MARK: Drawing

/// What goes with the next prompt.
struct AttachmentChips: View {
    let chips: [Chip]
    let theme: Theme
    /// On their way: none can be changed.
    var isLocked = false
    /// `nil` where they only say what a prompt carries.
    var onRemove: ((Chip) -> Void)?
    var onFit: (Chip, Fit) -> Void = { _, _ in }

    var body: some View {
        Flow(spacing: 4) {
            ForEach(chips) { chip in
                HStack(spacing: 6) {
                    if onRemove != nil, chip.staged.kind == "image", !chip.staged.isTooBig,
                        let preview = chip.staged.preview
                    {
                        Thumbnail(path: preview)
                    } else {
                        Image(systemName: chip.staged.kind == "image" ? "photo" : "doc.text")
                            .foregroundStyle(Color(hex: theme.text3))
                    }
                    Text(verbatim: chip.staged.name ?? "").foregroundStyle(Color(hex: theme.foreground))
                        .truncationMode(.middle).frame(maxWidth: 260).fixedSize(horizontal: true, vertical: false)
                    Text(Chip.details(chip.staged, isFitting: chip.isFitting))
                        .foregroundStyle(Color(hex: chip.staged.isTooBig ? theme.warn : theme.text3))
                    if let onRemove, !isLocked {
                        if chip.staged.isTooBig, !chip.isFitting {
                            choice("Scale down") { onFit(chip, .scaled) }
                            Text("·").foregroundStyle(Color(hex: theme.text3))
                            choice("Send as path") { onFit(chip, .path) }
                        }
                        Button("×") { onRemove(chip) }
                            .buttonStyle(.plain)
                            .foregroundStyle(Color(hex: theme.text3))
                            .accessibilityLabel("Remove \(chip.staged.name ?? "")")
                    }
                }
                .padding(.horizontal, 8)
                .frame(height: 28)
                .background(Color(hex: theme.surface), in: .rect(cornerRadius: 4))
                .overlay {
                    RoundedRectangle(cornerRadius: 4)
                        .strokeBorder(Color(hex: chip.staged.isTooBig ? theme.warn : theme.surfaceHigh))
                }
                .help(chip.staged.name ?? "")
            }
        }
        .font(.system(size: 12, design: .monospaced))
        .lineLimit(1)
    }

    private func choice(_ label: String, _ action: @escaping () -> Void) -> some View {
        Button(label, action: action).buttonStyle(.plain).foregroundStyle(Color(hex: theme.accent))
    }
}

/// The user's own image, small.
private struct Thumbnail: View {
    let path: String
    @State private var image: CGImage?

    var body: some View {
        Group {
            if let image {
                Image(decorative: image, scale: 2).resizable().scaledToFill()
            } else {
                Color.clear
            }
        }
        .frame(width: 20, height: 20)
        .clipShape(.rect(cornerRadius: 2))
        .task(id: path) {
            image = await Task.detached { [path] in Self.draw(path) }.value
        }
    }

    private nonisolated static func draw(_ path: String) -> CGImage? {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: 80,
            kCGImageSourceCreateThumbnailWithTransform: true,
        ]
        guard let source = CGImageSourceCreateWithURL(URL(filePath: path) as CFURL, nil) else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}

/// Shown while files are over the window.
struct DropHint: View {
    let theme: Theme

    var body: some View {
        Text(
            "Drop to attach · images go as images, text files as their contents, anything else as its path"
        )
        .font(.system(size: 13, weight: .medium))
        .multilineTextAlignment(.center)
        .foregroundStyle(Color(hex: theme.accent))
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(hex: theme.background).opacity(0.9), in: .rect(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color(hex: theme.accent), lineWidth: 2) }
        .padding(12)
        .allowsHitTesting(false)
    }
}
