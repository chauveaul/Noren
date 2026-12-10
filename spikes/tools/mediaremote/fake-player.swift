// Publishes a fake "now playing" item (no audio) for N seconds so Now Playing readers have
// something to read. M0 spike, NORE-47.
import AppKit
import MediaPlayer
let secs = Double(CommandLine.arguments.dropFirst().first ?? "20") ?? 20
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let center = MPNowPlayingInfoCenter.default()
center.nowPlayingInfo = [
    MPMediaItemPropertyTitle: "noren spike track",
    MPMediaItemPropertyArtist: "noren",
    MPMediaItemPropertyAlbumTitle: "M0",
    MPMediaItemPropertyPlaybackDuration: 240.0,
    MPNowPlayingInfoPropertyElapsedPlaybackTime: 42.0,
    MPNowPlayingInfoPropertyPlaybackRate: 1.0,
]
center.playbackState = .playing
let cc = MPRemoteCommandCenter.shared()
cc.playCommand.addTarget { _ in print("received play"); return .success }
cc.pauseCommand.addTarget { _ in print("received pause"); center.playbackState = .paused; return .success }
cc.togglePlayPauseCommand.addTarget { _ in print("received toggle"); return .success }
DispatchQueue.main.asyncAfter(deadline: .now() + secs) { exit(0) }
app.run()
