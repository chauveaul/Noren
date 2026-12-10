// Minimal reimplementation of the mediaremote-adapter idea: a dylib that calls MediaRemote and
// prints JSON. Loaded into /usr/bin/perl (an Apple platform binary that MediaRemote still
// serves on macOS 15.4+). M0 spike, NORE-47.
#import <Foundation/Foundation.h>
#include <dlfcn.h>

typedef void (*GetInfoFn)(dispatch_queue_t, void (^)(NSDictionary *));
typedef void (*GetPidFn)(dispatch_queue_t, void (^)(int));
typedef Boolean (*SendCommandFn)(int command, NSDictionary *options);

void noren_nowplaying(void) {
    void *h = dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_LAZY);
    GetInfoFn getInfo = (GetInfoFn)dlsym(h, "MRMediaRemoteGetNowPlayingInfo");
    GetPidFn getPid = (GetPidFn)dlsym(h, "MRMediaRemoteGetNowPlayingApplicationPID");
    SendCommandFn send = (SendCommandFn)dlsym(h, "MRMediaRemoteSendCommand");
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    __block NSMutableDictionary *out = [NSMutableDictionary dictionary];
    getInfo(dispatch_get_global_queue(0, 0), ^(NSDictionary *info) {
        out[@"keys"] = @(info.count);
        for (NSString *k in @[@"kMRMediaRemoteNowPlayingInfoTitle", @"kMRMediaRemoteNowPlayingInfoArtist",
                               @"kMRMediaRemoteNowPlayingInfoAlbum", @"kMRMediaRemoteNowPlayingInfoDuration",
                               @"kMRMediaRemoteNowPlayingInfoElapsedTime", @"kMRMediaRemoteNowPlayingInfoPlaybackRate"]) {
            id v = info[k];
            if (v) out[[k substringFromIndex:32]] = v;
        }
        NSData *art = info[@"kMRMediaRemoteNowPlayingInfoArtworkData"];
        out[@"ArtworkBytes"] = @(art.length);
        dispatch_semaphore_signal(sem);
    });
    dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
    getPid(dispatch_get_global_queue(0, 0), ^(int pid) { out[@"pid"] = @(pid); dispatch_semaphore_signal(sem); });
    dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
    const char *cmd = getenv("NOREN_MR_COMMAND");  // e.g. 2 = kMRTogglePlayPause
    if (cmd) out[@"command_sent"] = @(send(atoi(cmd), nil));
    NSData *json = [NSJSONSerialization dataWithJSONObject:out options:NSJSONWritingSortedKeys error:nil];
    printf("%s\n", json.bytes ? [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding].UTF8String : "{}");
}
