// ScreenCaptureKit capture of one app's top-edge windows (the per-app menu bar windows that host
// its status items on macOS 26+), cropped to each Accessibility status-item frame.
// Usage: sck-capture <owner-name> <out-dir> [x,w ...]   (x and width in points, from spike-tray list)
import AppKit
import ScreenCaptureKit

let args = CommandLine.arguments
let owner = args[1], outDir = args[2]
let crops: [(Double, Double)] = args.dropFirst(3).compactMap {
    let p = $0.split(separator: ",").compactMap { Double($0) }; return p.count == 2 ? (p[0], p[1]) : nil
}
_ = NSApplication.shared  // connects to the WindowServer (CGS init)
var done = false
Task {
    defer { done = true }
    do {
        let t0 = Date()
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        print(String(format: "SCShareableContent: %d windows in %.0f ms", content.windows.count, Date().timeIntervalSince(t0) * 1000))
        let wins = content.windows.filter { w in
            let name = w.owningApplication?.applicationName ?? "WindowServer"
            let ownerOk = owner == "*" || name == owner || (owner.hasPrefix("layer") && w.windowLayer == Int(owner.dropFirst(5)))
            return ownerOk && w.frame.minY < 2 && w.frame.height <= 40
        }
        for w in wins {
            let filter = SCContentFilter(desktopIndependentWindow: w)
            let cfg = SCStreamConfiguration()
            cfg.width = Int(w.frame.width * 2); cfg.height = Int(w.frame.height * 2)
            cfg.showsCursor = false
            cfg.ignoreShadowsSingleWindow = true
            let t1 = Date()
            let img = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
            let ms = Date().timeIntervalSince(t1) * 1000
            let rep = NSBitmapImageRep(cgImage: img)
            var opaque = 0
            for y in stride(from: 0, to: rep.pixelsHigh, by: 2) { for x in stride(from: 0, to: rep.pixelsWide, by: 2) where (rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.1 { opaque += 1 } }
            print("owner \(w.owningApplication?.applicationName ?? "-") title \(w.title ?? "-")")
            print(String(format: "window %d layer %d onscreen %@: %dx%d px in %.0f ms, opaque samples %d", w.windowID, w.windowLayer, w.isOnScreen ? "yes" : "no", img.width, img.height, ms, opaque))
            let base = "\(outDir)/w\(w.windowID)"
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: base + ".png"))
            for (x, width) in crops {
                if let c = img.cropping(to: CGRect(x: x * 2, y: 0, width: width * 2, height: Double(img.height))) {
                    try NSBitmapImageRep(cgImage: c).representation(using: .png, properties: [:])!
                        .write(to: URL(fileURLWithPath: "\(base)-x\(Int(x)).png"))
                }
            }
        }
    } catch { print("error: \(error)") }
}
while !done { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
