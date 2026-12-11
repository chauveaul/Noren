// One 1280×720 slide for the demo video (NORE-532): a gradient, an optional title and lines of
// text (code in monospace), and an optional image centered below.
//   swift slide.swift out.png "title" "line1|line2" [image.png]
import AppKit
let a = CommandLine.arguments
let (W, H) = (1280, 720)
let cs = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
let g = CGGradient(colorsSpace: cs, colors: [CGColor(srgbRed: 0.10, green: 0.11, blue: 0.18, alpha: 1),
                                              CGColor(srgbRed: 0.24, green: 0.15, blue: 0.27, alpha: 1)] as CFArray,
                   locations: [0, 1])!
ctx.drawLinearGradient(g, start: .zero, end: CGPoint(x: W, y: H), options: [])
let gc = NSGraphicsContext(cgContext: ctx, flipped: false)
NSGraphicsContext.current = gc
func draw(_ s: String, _ font: NSFont, _ color: NSColor, y: CGFloat) -> CGFloat {
    let attr: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
    let str = NSAttributedString(string: s, attributes: attr)
    let size = str.size()
    str.draw(at: CGPoint(x: (CGFloat(W) - size.width) / 2, y: y - size.height))
    return y - size.height
}
var y = CGFloat(H) - 90
let title = a[2]
if !title.isEmpty {
    y = draw(title, NSFont.systemFont(ofSize: 54, weight: .bold), .white, y: y) - 24
}
let lines = a[3].isEmpty ? [] : a[3].components(separatedBy: "|")
for l in lines {
    let code = l.hasPrefix("$ ") || l.hasPrefix("changed") || l.hasPrefix("check")
    let font = code ? NSFont.monospacedSystemFont(ofSize: 20, weight: .regular) : NSFont.systemFont(ofSize: 26)
    let color = code ? NSColor(srgbRed: 0.80, green: 0.84, blue: 0.96, alpha: 1) : NSColor(white: 0.85, alpha: 1)
    y = draw(l, font, color, y: y) - 10
}
if a.count > 4, let img = NSImage(contentsOfFile: a[4]) {
    let maxW = CGFloat(W) - 120, maxH = max(y - 60, 80)
    let s = min(maxW / img.size.width, maxH / img.size.height, 1)
    let r = CGRect(x: (CGFloat(W) - img.size.width * s) / 2, y: (y - 30 - img.size.height * s) / 2 + 20,
                   width: img.size.width * s, height: img.size.height * s)
    img.draw(in: r)
}
NSGraphicsContext.current = nil
let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[1]))
