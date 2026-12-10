// Opens one green window, puts it in its own fullscreen Space for N seconds, then quits.
// Used to test whether another app's panel (noren) still shows in that Space.
import AppKit
let secs = Double(CommandLine.arguments.dropFirst().first ?? "4") ?? 4
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let w = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 500, height: 300),
                 styleMask: [.titled, .resizable], backing: .buffered, defer: false)
w.collectionBehavior = [.fullScreenPrimary]
w.backgroundColor = .systemGreen
app.activate(ignoringOtherApps: true)
w.makeKeyAndOrderFront(nil)
DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { w.toggleFullScreen(nil) }
DispatchQueue.main.asyncAfter(deadline: .now() + secs) { w.toggleFullScreen(nil) }
DispatchQueue.main.asyncAfter(deadline: .now() + secs + 1.5) { app.terminate(nil) }
app.run()
