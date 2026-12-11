// Visual diff for NORE-426 (scripts/visual-diff/run.sh): puts noren's offscreen bar
// (`noren msg screenshot`), scaled, on the reference's canvas over its background, and counts
// the pixels that differ, split into text (glyphs ±3px, the active button) and the rest.
//   swift diff.swift reference.png noren.png offsetX offsetY diff.png overlay.png
//         [scale [x0 x1 [y0 y1]]]
import CoreGraphics
import Foundation
import ImageIO

func load(_ p: String) -> CGImage {
    let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: p) as CFURL, nil)!
    return CGImageSourceCreateImageAtIndex(src, 0, nil)!
}
func rgba(_ img: CGImage, _ w: Int, _ h: Int, under: CGImage? = nil, at: (Int, Int) = (0, 0),
          fill: [UInt8]? = nil, scale: Double = 1) -> [UInt8] {
    var buf = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(data: &buf, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                        space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    if let f = fill {
        ctx.setFillColor(red: CGFloat(f[0]) / 255, green: CGFloat(f[1]) / 255, blue: CGFloat(f[2]) / 255, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
    }
    // CG's origin is bottom-left: y from the top becomes h - y - height.
    ctx.interpolationQuality = .high
    let (iw, ih) = (Double(img.width) * scale, Double(img.height) * scale)
    ctx.draw(img, in: CGRect(x: Double(at.0), y: Double(h - at.1) - ih, width: iw, height: ih))
    return buf
}
func save(_ buf: [UInt8], _ w: Int, _ h: Int, _ p: String) {
    var b = buf
    let ctx = CGContext(data: &b, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                        space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let dst = CGImageDestinationCreateWithURL(URL(fileURLWithPath: p) as CFURL, "public.png" as CFString, 1, nil)!
    CGImageDestinationAddImage(dst, ctx.makeImage()!, nil)
    CGImageDestinationFinalize(dst)
}

let a = CommandLine.arguments
let ref = load(a[1]), bar = load(a[2])
let (ox, oy) = (Int(a[3])!, Int(a[4])!)
let scale = a.count > 7 ? Double(a[7])! : 1.0
let rx0 = a.count > 9 ? Int(a[8])! : 0
let rx1 = a.count > 9 ? Int(a[9])! : Int.max
// Rows of the reference's own crop (screen edges) to leave out.
let ry0 = a.count > 11 ? Int(a[10])! : 0
let ry1 = a.count > 11 ? Int(a[11])! : Int.max
let (w, h) = (ref.width, ref.height)
let r = rgba(ref, w, h)
// The reference's desktop background, from its top-left corner row.
let bi = 4 * (48 * w + 500)
let bg = [r[bi], r[bi + 1], r[bi + 2]]
let n = rgba(bar, w, h, at: (ox, oy), fill: bg, scale: scale)
var diff = [UInt8](repeating: 0, count: w * h * 4)
var over = [UInt8](repeating: 0, count: w * h * 4)
var bad = 0, badText = 0
// Text mask: bright pixels in either image, grown by 3px so antialiased glyph edges count as text.
var textMask = [Bool](repeating: false, count: w * h)
for y in 0..<h { for x in 0..<w {
    let i = 4 * (y * w + x)
    let bright = max((Int(r[i]) * 3 + Int(r[i + 1]) * 6 + Int(r[i + 2])) / 10,
                     (Int(n[i]) * 3 + Int(n[i + 1]) * 6 + Int(n[i + 2])) / 10) > 90
    if bright { for dy in -3...3 { for dx in -3...3 {
        let (yy, xx) = (y + dy, x + dx)
        if yy >= 0 && yy < h && xx >= 0 && xx < w { textMask[yy * w + xx] = true }
    } } }
} }
// Columns where the reference has text-like contrast (glyphs), to split text from geometry.
func lum(_ b: [UInt8], _ i: Int) -> Int { (Int(b[i]) * 3 + Int(b[i + 1]) * 6 + Int(b[i + 2])) / 10 }
for y in 0..<h where y >= ry0 && y < ry1 {
    for x in 0..<w where x >= rx0 && x < rx1 {
        let i = 4 * (y * w + x)
        let d = (0..<3).map { abs(Int(r[i + $0]) - Int(n[i + $0])) }.max()!
        let text = textMask[y * w + x]
        if d > 24 {
            bad += 1
            if text { badText += 1 }
            diff[i] = text ? 255 : 255; diff[i + 1] = text ? 200 : 0; diff[i + 2] = 0; diff[i + 3] = 255
        } else {
            diff[i] = r[i] / 3; diff[i + 1] = r[i + 1] / 3; diff[i + 2] = r[i + 2] / 3; diff[i + 3] = 255
        }
        // Overlay: reference in red, noren in cyan.
        over[i] = r[i]; over[i + 1] = n[i + 1]; over[i + 2] = n[i + 2]; over[i + 3] = 255
    }
}
let total = (min(h, ry1) - ry0) * (min(w, rx1) - rx0)
print(String(format: "canvas %dx%d, background %d,%d,%d", w, h, bg[0], bg[1], bg[2]))
print(String(format: "pixels off by more than 24/255: %.2f%% (%d), of which text (glyphs ±3px, active button): %.2f%%, geometry and fills: %.2f%%",
             100 * Double(bad) / Double(total), bad, 100 * Double(badText) / Double(total),
             100 * Double(bad - badText) / Double(total)))
save(diff, w, h, a[5])
save(over, w, h, a[6])
