import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)

extension DesignModel {
    var title: String { "Design · \(project ?? "?") · \(design.title)" }

    /// How long ago, as on Linux.
    static func ago(_ milliseconds: Double, now: Date = .now) -> String {
        let age = Entry.age(milliseconds, now: now)
        return age == "just now" ? age : age + " ago"
    }

    static func line(of revision: Design.Revision, now: Date = .now) -> String {
        ["rev \(revision.rev)", revision.summary, ago(revision.openedAt, now: now)]
            .filter { !$0.isEmpty }.joined(separator: "  ·  ")
    }
}

/// The inside of a design window: what it is, the page, and a footer, laid
/// out as in the Linux one (shell/design/DesignWindow.qml).
struct DesignView: View {
    let model: DesignModel
    let theme: Theme
    let buttons: WindowButtons

    var body: some View {
        VStack(spacing: 0) {
            DesignHeader(model: model, theme: theme, buttons: buttons)
            page.frame(maxWidth: .infinity, maxHeight: .infinity)
            footer
        }
        .background(Color(hex: theme.background))
        .ignoresSafeArea()
    }

    @ViewBuilder private var page: some View {
        if let problem = model.problem {
            HStack(spacing: 12) {
                Text(verbatim: problem).font(.system(size: 14)).foregroundStyle(Color(hex: theme.text2))
                    .fixedSize(horizontal: false, vertical: true)
                Button("Reload") { model.reload() }
            }
            .padding(24)
        } else if let page = model.page {
            PageHost(page: page)
        } else {
            Color.clear
        }
    }

    private var footer: some View {
        HStack(spacing: 12) {
            Text(verbatim: model.status ?? "")
                .foregroundStyle(Color(hex: theme.error)).truncationMode(.tail)
                .help(model.status ?? "")
            Spacer(minLength: 0)
            Text("Cmd+R reload  ·  Cmd+W close").foregroundStyle(Color(hex: theme.text3))
                .fixedSize()
        }
        .font(hint)
        .lineLimit(1)
        .padding(.horizontal, 16)
        .frame(height: 32)
        .background(Color(hex: theme.surface))
        .overlay(alignment: .top) { Color(hex: theme.surfaceHigh).frame(height: 1) }
    }
}

private struct DesignHeader: View {
    let model: DesignModel
    let theme: Theme
    let buttons: WindowButtons
    @State private var showsRevisions = false
    /// Beside other windows there is not room for all of it.
    @State private var isWide = true

    private var design: Design { model.design }

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: model.title).font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color(hex: theme.foreground)).truncationMode(.tail)
                    .accessibilityAddTraits(.isHeader)
                HStack(spacing: 0) {
                    Text(verbatim: isWide ? design.path : (design.path as NSString).lastPathComponent)
                        .truncationMode(.middle)
                    Text(verbatim: "  ·  ").fixedSize()
                    revision.fixedSize()
                    if !design.revSummary.isEmpty {
                        Text(verbatim: "  ·  " + design.revSummary).truncationMode(.tail)
                    }
                }
                .font(hint)
                .foregroundStyle(Color(hex: theme.text3))
            }
            .lineLimit(1)
            .help(design.path + (design.revSummary.isEmpty ? "" : "\n" + design.revSummary))
            .frame(maxWidth: .infinity, alignment: .leading)
            controls.layoutPriority(1)
        }
        .padding(.leading, buttons.width)
        .padding(.trailing, 16)
        .frame(height: 52)
        .onGeometryChange(for: Bool.self) { $0.size.width >= 860 } action: { isWide = $0 }
        .background(Color(hex: theme.surface))
        .overlay(alignment: .bottom) { Color(hex: theme.surfaceHigh).frame(height: 1) }
    }

    private var revision: some View {
        Button {
            showsRevisions.toggle()
        } label: {
            Text(verbatim: "rev \(design.rev)").underline(design.revisions.count > 1).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Revision \(design.rev), show all")
        .popover(isPresented: $showsRevisions, arrowEdge: .bottom) {
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(design.revisions, id: \.rev) { revision in
                        Text(verbatim: DesignModel.line(of: revision))
                            .font(hint).foregroundStyle(Color(hex: theme.text2))
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.horizontal, 8).padding(.vertical, 2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(
                                revision.rev == design.rev ? Color(hex: theme.surfaceHigh) : .clear,
                                in: .rect(cornerRadius: 8))
                    }
                }
                .padding(8)
            }
            .frame(width: 420)
            .frame(maxHeight: 320)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var controls: some View {
        HStack(spacing: 8) {
            if isWide {
                Text(design.remote ? "remote loads allowed" : "remote loads are off")
                    .font(hint).foregroundStyle(Color(hex: theme.text3))
            }
            if !design.remote {
                Button(isWide ? "Allow" : "Allow remote", action: model.allowRemote)
                    .help("Let this design load from the network: images, scripts, fonts and data.")
            }
            if model.changes > 0 {
                Toggle("Changes", isOn: Binding { model.showsChanges } set: { _ in model.toggleChanges() })
                    .toggleStyle(.button)
                    .help("Outline what changed in rev \(design.rev)")
            }
            Button("Reload") { model.reload() }
        }
        .controlSize(.small)
        .fixedSize()
    }
}

/// Shows a page's view, which outlives its time on screen.
private struct PageHost: NSViewRepresentable {
    let page: DesignPage

    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ host: NSView, context: Context) {
        guard page.view.superview !== host else { return }
        for view in host.subviews { view.removeFromSuperview() }
        page.view.frame = host.bounds
        page.view.autoresizingMask = [.width, .height]
        host.addSubview(page.view)
    }
}
