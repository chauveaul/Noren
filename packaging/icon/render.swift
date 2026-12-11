// Renders Noren's app icon (NORE-490): a noren, the split shop curtain the app is named after,
// hanging from a wooden rod, with a status bar's modules printed across it.
//   swift packaging/icon/render.swift <out.png> [size] [--layer background|curtain]
import AppKit
import CoreGraphics

let args = CommandLine.arguments
let out = args.count > 1 ? args[1] : "icon.png"
let size = args.count > 2 ? Int(args[2]) ?? 1024 : 1024
let layer = args.firstIndex(of: "--layer").map { args[$0 + 1] }
let s = CGFloat(size) / 1024

let cs = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
                    space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
// Top-left origin, 1024-unit canvas.
ctx.translateBy(x: 0, y: CGFloat(size))
ctx.scaleBy(x: s, y: -s)

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: a)
}
func gradient(_ a: UInt32, _ b: UInt32) -> CGGradient {
    CGGradient(colorsSpace: cs, colors: [rgb(a), rgb(b)] as CFArray, locations: [0, 1])!
}
func rounded(_ r: CGRect, _ radius: CGFloat) -> CGPath {
    CGPath(roundedRect: r, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

let tile = CGRect(x: 100, y: 100, width: 824, height: 824)

func background() {
    // The macOS icon grid: an 824-unit squircle-ish tile with a soft shadow.
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -12), blur: 28, color: rgb(0x000000, 0.35))
    ctx.addPath(rounded(tile, 186))
    ctx.setFillColor(rgb(0x181825))
    ctx.fillPath()
    ctx.restoreGState()
    ctx.saveGState()
    ctx.addPath(rounded(tile, 186))
    ctx.clip()
    ctx.drawLinearGradient(gradient(0x26263a, 0x11111b), start: CGPoint(x: 512, y: 100),
                           end: CGPoint(x: 512, y: 924), options: [])
    ctx.restoreGState()
}

func curtain() {
    // Rod.
    let rod = CGRect(x: 206, y: 250, width: 612, height: 34)
    ctx.saveGState()
    ctx.addPath(rounded(rod, 17))
    ctx.clip()
    ctx.drawLinearGradient(gradient(0xe2b97f, 0xa87a45), start: CGPoint(x: 0, y: rod.minY),
                           end: CGPoint(x: 0, y: rod.maxY), options: [])
    ctx.restoreGState()
    // Three panels, split like a noren, hanging from the rod.
    let top: CGFloat = 276, bottom: CGFloat = 748, gap: CGFloat = 16
    let left: CGFloat = 236, width: CGFloat = 552
    let panel = (width - 2 * gap) / 3
    let cloth = CGMutablePath()
    for i in 0..<3 {
        let x = left + CGFloat(i) * (panel + gap)
        let r = CGRect(x: x, y: top, width: panel, height: bottom - top)
        let p = CGMutablePath()
        // Square at the rod, rounded at the hem.
        p.move(to: CGPoint(x: r.minX, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX, y: r.maxY - 26))
        p.addQuadCurve(to: CGPoint(x: r.maxX - 26, y: r.maxY), control: CGPoint(x: r.maxX, y: r.maxY))
        p.addLine(to: CGPoint(x: r.minX + 26, y: r.maxY))
        p.addQuadCurve(to: CGPoint(x: r.minX, y: r.maxY - 26), control: CGPoint(x: r.minX, y: r.maxY))
        p.closeSubpath()
        cloth.addPath(p)
        ctx.saveGState()
        ctx.addPath(p)
        ctx.clip()
        ctx.drawLinearGradient(gradient(0x5b6ee1, 0x3a47a8), start: CGPoint(x: 0, y: top),
                               end: CGPoint(x: 0, y: bottom), options: [])
        // A fold of shade down each panel's side.
        ctx.setFillColor(rgb(0x000000, 0.10))
        ctx.fill(CGRect(x: r.maxX - 22, y: top, width: 22, height: r.height))
        ctx.restoreGState()
    }
    // The status bar printed across the curtain (split with it): modules as pills, one accent.
    ctx.saveGState()
    ctx.addPath(cloth)
    ctx.clip()
    let y: CGFloat = 430, h: CGFloat = 52
    let pills: [(CGFloat, CGFloat, UInt32)] = [
        (270, 56, 0xcdd6f4), (338, 56, 0xcdd6f4), (406, 56, 0xf5c2e7),
        (560, 92, 0xcdd6f4), (664, 92, 0xcdd6f4),
    ]
    for (x, w, c) in pills {
        ctx.addPath(rounded(CGRect(x: x, y: y, width: w, height: h), h / 2))
        ctx.setFillColor(rgb(c))
        ctx.fillPath()
    }
    // A thin underline, like a bar's bottom border.
    ctx.addPath(rounded(CGRect(x: 270, y: 512, width: 486, height: 10), 5))
    ctx.setFillColor(rgb(0xcdd6f4, 0.35))
    ctx.fillPath()
    ctx.restoreGState()
}

switch layer {
case "background": background()
case "curtain": curtain()
default: background(); curtain()
}

let img = ctx.makeImage()!
let rep = NSBitmapImageRep(cgImage: img)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
