// M0 spike (NORE-48): can an LSUIElement agent app get Location authorization and then read the
// Wi-Fi SSID through CoreWLAN? Logs to the path in argv[1] (or /tmp/noren-wifi-location.log).
import AppKit
import CoreLocation
import CoreWLAN

let logPath = CommandLine.arguments.dropFirst().first ?? "/tmp/noren-wifi-location.log"
FileManager.default.createFile(atPath: logPath, contents: nil)
let log = FileHandle(forWritingAtPath: logPath)!
func say(_ s: String) { log.write((s + "\n").data(using: .utf8)!) }

func statusName(_ s: CLAuthorizationStatus) -> String {
    switch s {
    case .notDetermined: return "notDetermined"
    case .restricted: return "restricted"
    case .denied: return "denied"
    case .authorizedAlways: return "authorizedAlways"
    default: return "other(\(s.rawValue))"
    }
}

final class Probe: NSObject, CLLocationManagerDelegate {
    let manager = CLLocationManager()
    func start() {
        manager.delegate = self
        say("bundle \(Bundle.main.bundleIdentifier ?? "-") status at launch: \(statusName(manager.authorizationStatus))")
        say("ssid before: \(CWWiFiClient.shared().interface()?.ssid() ?? "nil")")
        manager.requestAlwaysAuthorization()
    }
    func locationManagerDidChangeAuthorization(_ m: CLLocationManager) {
        say("authorization changed: \(statusName(m.authorizationStatus))")
        say("ssid now: \(CWWiFiClient.shared().interface()?.ssid() ?? "nil")")
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let probe = Probe()
probe.start()
let waitSecs = Double(CommandLine.arguments.dropFirst(2).first ?? "20") ?? 20
DispatchQueue.main.asyncAfter(deadline: .now() + waitSecs) {
    say("final status: \(statusName(probe.manager.authorizationStatus)), ssid: \(CWWiFiClient.shared().interface()?.ssid() ?? "nil")")
    exit(0)
}
app.run()
