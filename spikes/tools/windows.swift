// Lists on-screen windows (owner, layer, bounds) as TSV. `--top` keeps only windows that touch
// the top 60 pt of the main display. Used by the M0 spikes to see which window wins at a level.
import CoreGraphics
import Foundation

let onlyTop = CommandLine.arguments.contains("--top")
let opts: CGWindowListOption = [.optionOnScreenOnly]
let list = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) as? [[String: Any]] ?? []
print("layer\towner\tname\tx\ty\tw\th\talpha")
for w in list {
    let b = w[kCGWindowBounds as String] as? [String: CGFloat] ?? [:]
    let y = b["Y"] ?? 0, h = b["Height"] ?? 0
    if onlyTop && !(y < 60 && h < 200) { continue }
    let layer = w[kCGWindowLayer as String] as? Int ?? 0
    let owner = w[kCGWindowOwnerName as String] as? String ?? "?"
    let name = w[kCGWindowName as String] as? String ?? ""
    let alpha = w[kCGWindowAlpha as String] as? Double ?? 1
    print("\(layer)\t\(owner)\t\(name)\t\(b["X"] ?? 0)\t\(y)\t\(b["Width"] ?? 0)\t\(h)\t\(alpha)")
}
