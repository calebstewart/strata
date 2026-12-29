import ImageIO
import SwiftUI

/// The selected clip under the list. Always as high, so that moving the
/// selection does not resize the palette.
struct ClipPreview: View {
    static let height: CGFloat = 188

    let clip: Clip
    let theme: Theme
    @State private var image: CGImage?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Group {
                if case .image(let data, _, _, _) = clip.content {
                    ZStack {
                        if let image {
                            Image(decorative: image, scale: 2).resizable().scaledToFit()
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .task(id: clip.id) { image = await Self.thumbnail(data) }
                } else {
                    Text(clip.preview)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(Color(hex: theme.foreground))
                        .lineLimit(Clip.previewLines)
                        .frame(maxWidth: .infinity, alignment: .topLeading)
                }
            }
            .frame(maxHeight: .infinity, alignment: .topLeading)
            HStack {
                Text(clip.more)
                Spacer()
                Text(clip.info)
            }
            .font(.system(size: 11, design: .monospaced))
            .foregroundStyle(Color(hex: theme.text3))
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 12)
        .frame(height: Self.height)
        .overlay(alignment: .top) {
            Rectangle().fill(Color(hex: theme.surfaceHigh)).frame(height: 1)
        }
    }

    @concurrent private nonisolated static func thumbnail(_ data: Data) async -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 1440,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}
