// Quick Look thumbnail extension for glTF, FBX and .vox files (macOS makes USD
// thumbnails itself).
//
// Finder asks the extension for a thumbnail; the extension renders it with
// the Rust CPU renderer (libmv_quicklook.a, see
// crates/mv-quicklook/include/mv_quicklook.h) and draws the image into the
// reply's context. Built by platform/macos/bundle.sh with swiftc; no Xcode
// project.

import CoreGraphics
import Foundation
import QuickLookThumbnailing

@objc(MVThumbnailProvider)
final class ThumbnailProvider: QLThumbnailProvider {
    override func provideThumbnail(
        for request: QLFileThumbnailRequest,
        _ handler: @escaping (QLThumbnailReply?, Error?) -> Void
    ) {
        // maximumSize is in points; render at the screen's pixel density.
        let side = min(request.maximumSize.width, request.maximumSize.height)
        let pixels = UInt32(max(16, min(1024, (side * request.scale).rounded())))

        var image = MvImage()
        let status = request.fileURL.withUnsafeFileSystemRepresentation { path -> Int32 in
            guard let path else { return 1 }  // MV_BAD_ARGUMENT
            return mv_quicklook_render(path, pixels, &image)
        }
        // makeImage copies the pixels, so the Rust buffer can go right away.
        let cgImage = status == 0 ? makeImage(image) : nil
        mv_quicklook_free(&image)

        guard let cgImage else {
            handler(nil, NSError(
                domain: "ModelViewerThumbnail", code: Int(status),
                userInfo: [NSLocalizedDescriptionKey: "Cannot render a thumbnail (code \(status))"]))
            return
        }
        let size = CGSize(width: side, height: side)
        handler(QLThumbnailReply(contextSize: size) { context in
            context.interpolationQuality = .high
            context.draw(cgImage, in: CGRect(origin: .zero, size: size))
            return true
        }, nil)
    }
}

/// An sRGB CGImage from premultiplied RGBA8 pixels (copied).
private func makeImage(_ image: MvImage) -> CGImage? {
    guard let pixels = image.pixels, image.width > 0, image.height > 0,
          let data = CFDataCreate(nil, pixels, image.len),
          let provider = CGDataProvider(data: data),
          let space = CGColorSpace(name: CGColorSpace.sRGB)
    else { return nil }
    return CGImage(
        width: Int(image.width), height: Int(image.height),
        bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: Int(image.width) * 4,
        space: space,
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
        provider: provider, decode: nil, shouldInterpolate: true,
        intent: .defaultIntent)
}
