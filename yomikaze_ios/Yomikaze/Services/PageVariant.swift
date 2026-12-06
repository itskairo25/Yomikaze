import CoreGraphics
import Foundation
import UIKit

enum PageHalf {
    case left
    case right
}

// a page as the reader shows it: the plain link, or with "#yk=" ops after it.
// c cuts plain borders off, l and r show only the left or right half of a wide page.
// the same marks are used by the windows app. the image itself is always fetched and
// stored by the plain link.
enum PageVariant {
    private static let mark = "#yk="

    static func make(_ url: URL, crop: Bool, half: PageHalf?) -> URL {
        let plain = base(url)
        var ops = ""
        if crop {
            ops += "c"
        }
        switch half {
        case .left: ops += "l"
        case .right: ops += "r"
        case nil: break
        }
        guard !ops.isEmpty else { return plain }
        return URL(string: plain.absoluteString + mark + ops) ?? plain
    }

    static func base(_ url: URL) -> URL {
        let text = url.absoluteString
        guard let range = text.range(of: mark) else { return url }
        return URL(string: String(text[..<range.lowerBound])) ?? url
    }

    private static func ops(_ url: URL) -> Substring {
        let text = url.absoluteString
        guard let range = text.range(of: mark) else { return "" }
        return text[range.upperBound...]
    }

    static func half(_ url: URL) -> PageHalf? {
        let ops = Self.ops(url)
        if ops.contains("l") {
            return .left
        }
        if ops.contains("r") {
            return .right
        }
        return nil
    }

    static func crops(_ url: URL) -> Bool {
        ops(url).contains("c")
    }

    static func isPlain(_ url: URL) -> Bool {
        ops(url).isEmpty
    }

    // the half first, then the border crop
    static func process(_ image: UIImage, url: URL) -> UIImage {
        let half = Self.half(url)
        let crop = crops(url)
        guard half != nil || crop, var picture = image.cgImage else { return image }
        if let half {
            let width = picture.width / 2
            let x = half == .left ? 0 : picture.width - width
            if width > 0, let cut = picture.cropping(to: CGRect(x: x, y: 0, width: width, height: picture.height)) {
                picture = cut
            }
        }
        if crop, let box = borderBox(picture), let cut = picture.cropping(to: box) {
            picture = cut
        }
        return UIImage(cgImage: picture, scale: image.scale, orientation: .up)
    }

    // the part of the page inside plain white or black margins, nil when there are none.
    // the page is looked at in a small copy, which is plenty to find straight edges.
    static func borderBox(_ image: CGImage) -> CGRect? {
        let longest = Double(max(image.width, image.height))
        guard longest > 0 else { return nil }
        let scale = min(1.0, 800.0 / longest)
        let width = max(Int(Double(image.width) * scale), 1)
        let height = max(Int(Double(image.height) * scale), 1)
        guard width >= 64, height >= 64 else { return nil }

        var pixels = [UInt8](repeating: 255, count: width * height * 4)
        let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(
                data: buffer.baseAddress,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: width * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else {
                return false
            }
            context.interpolationQuality = .medium
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard drawn else { return nil }

        func luma(_ x: Int, _ y: Int) -> Int {
            let index = (y * width + x) * 4
            return (Int(pixels[index]) * 299 + Int(pixels[index + 1]) * 587 + Int(pixels[index + 2]) * 114) / 1000
        }

        // the corners decide whether the border is white or black
        let corners = [luma(1, 1), luma(width - 2, 1), luma(1, height - 2), luma(width - 2, height - 2)]
        let white = corners.filter { $0 >= 232 }.count >= 3
        let black = corners.filter { $0 <= 24 }.count >= 3
        guard white || black else { return nil }

        func plain(_ value: Int) -> Bool {
            white ? value >= 226 : value <= 30
        }
        // a line counts as border when nearly every sampled pixel is plain, scan specks are allowed
        func rowPlain(_ y: Int) -> Bool {
            let total = max(width / 2, 1)
            var hits = 0
            for x in stride(from: 0, to: width, by: 2) where plain(luma(x, y)) {
                hits += 1
            }
            return hits * 1000 >= total * 995
        }
        func columnPlain(_ x: Int) -> Bool {
            let total = max(height / 2, 1)
            var hits = 0
            for y in stride(from: 0, to: height, by: 2) where plain(luma(x, y)) {
                hits += 1
            }
            return hits * 1000 >= total * 995
        }

        var top = 0
        while top < height / 3 && rowPlain(top) {
            top += 1
        }
        var bottom = height
        while bottom > height - height / 3 && rowPlain(bottom - 1) {
            bottom -= 1
        }
        var left = 0
        while left < width / 3 && columnPlain(left) {
            left += 1
        }
        var right = width
        while right > width - width / 3 && columnPlain(right - 1) {
            right -= 1
        }

        // a thin margin keeps the drawing off the screen edge
        let pad = 2
        left = max(left - pad, 0)
        top = max(top - pad, 0)
        right = min(right + pad, width)
        bottom = min(bottom + pad, height)
        let changed = left > 0 || top > 0 || right < width || bottom < height
        guard changed, right > left + 32, bottom > top + 32 else { return nil }

        // back to the size of the real page
        let factor = Double(image.width) / Double(width)
        let box = CGRect(
            x: Double(left) * factor,
            y: Double(top) * Double(image.height) / Double(height),
            width: Double(right - left) * factor,
            height: Double(bottom - top) * Double(image.height) / Double(height)
        ).integral
        return box.intersection(CGRect(x: 0, y: 0, width: image.width, height: image.height))
    }
}
