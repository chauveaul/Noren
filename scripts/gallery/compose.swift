// Puts a bar screenshot on a neutral gradient "wallpaper" with some margin (NORE-522).
//   swift compose.swift <bar.png> <out.png> dark|light
import AppKit
let a = CommandLine.arguments
let bar = NSImage(contentsOfFile: a[1])!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
let dark = a[3] == "dark"
let pad = 48, w = bar.width + 2 * pad, h = bar.height + 2 * pad
let cs = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
let colors = dark
    ? [CGColor(srgbRed: 0.16, green: 0.19, blue: 0.30, alpha: 1), CGColor(srgbRed: 0.35, green: 0.22, blue: 0.36, alpha: 1)]
    : [CGColor(srgbRed: 0.74, green: 0.83, blue: 0.93, alpha: 1), CGColor(srgbRed: 0.95, green: 0.80, blue: 0.78, alpha: 1)]
let g = CGGradient(colorsSpace: cs, colors: colors as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(g, start: .zero, end: CGPoint(x: w, y: h), options: [])
ctx.draw(bar, in: CGRect(x: pad, y: pad, width: bar.width, height: bar.height))
let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[2]))
