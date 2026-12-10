// noren's Now Playing adapter (NORE-354). MediaRemote stopped answering third-party processes
// in macOS 15.4, but still serves Apple platform binaries, so noren loads this dylib into
// /usr/bin/perl (DynaLoader) and talks to it over pipes (docs/spikes/sensors.md, ADR-008):
//
// - stdout: one JSON object per line whenever Now Playing changes.
// - stdin: `cmd <n>` sends MRMediaRemoteSendCommand(n) (0 play, 1 pause, 2 toggle, 3 stop,
//   4 next, 5 previous); `seek <seconds>` sets the position. EOF (noren gone) exits.
//
// Artwork is written to $NOREN_MR_ART_DIR/<hash>.img when it changes and reported as a path.
#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#include <dlfcn.h>
#include <stdio.h>

typedef void (*GetInfoFn)(dispatch_queue_t, void (^)(NSDictionary *));
typedef void (*GetPidFn)(dispatch_queue_t, void (^)(int));
typedef void (*GetPlayingFn)(dispatch_queue_t, void (^)(Boolean));
typedef Boolean (*SendCommandFn)(int, NSDictionary *);
typedef void (*RegisterFn)(dispatch_queue_t);
typedef void (*SetElapsedFn)(double);

static GetInfoFn get_info;
static GetPidFn get_pid;
static GetPlayingFn get_playing;
static SendCommandFn send_command;
static SetElapsedFn set_elapsed;
static dispatch_queue_t queue;
static NSString *art_dir;

static id clean(id v) {
    if ([v isKindOfClass:[NSDate class]]) return @([(NSDate *)v timeIntervalSince1970]);
    if ([v isKindOfClass:[NSString class]] || [v isKindOfClass:[NSNumber class]]) return v;
    return nil;
}

static void emit(void) {
    get_info(queue, ^(NSDictionary *info) {
      get_pid(queue, ^(int pid) {
        get_playing(queue, ^(Boolean playing) {
          NSMutableDictionary *out = [NSMutableDictionary dictionary];
          NSDictionary *keys = @{
              @"title" : @"kMRMediaRemoteNowPlayingInfoTitle",
              @"artist" : @"kMRMediaRemoteNowPlayingInfoArtist",
              @"album" : @"kMRMediaRemoteNowPlayingInfoAlbum",
              @"album_artist" : @"kMRMediaRemoteNowPlayingInfoAlbumArtist",
              @"duration" : @"kMRMediaRemoteNowPlayingInfoDuration",
              @"elapsed" : @"kMRMediaRemoteNowPlayingInfoElapsedTime",
              @"rate" : @"kMRMediaRemoteNowPlayingInfoPlaybackRate",
              @"timestamp" : @"kMRMediaRemoteNowPlayingInfoTimestamp",
          };
          for (NSString *k in keys) {
              id v = clean(info[keys[k]]);
              if (v) out[k] = v;
          }
          out[@"playing"] = @(playing);
          out[@"pid"] = @(pid);
          out[@"has_info"] = @(info.count > 0);
          if (pid > 0) {
              NSRunningApplication *app =
                  [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
              if (app.bundleIdentifier) out[@"bundle"] = app.bundleIdentifier;
              if (app.localizedName) out[@"name"] = app.localizedName;
          }
          NSData *art = info[@"kMRMediaRemoteNowPlayingInfoArtworkData"];
          if (art.length && art_dir) {
              NSString *path = [art_dir
                  stringByAppendingPathComponent:[NSString stringWithFormat:@"%lx-%lu.img",
                                                                             (unsigned long)art.hash,
                                                                             (unsigned long)art.length]];
              if (![[NSFileManager defaultManager] fileExistsAtPath:path])
                  [art writeToFile:path atomically:YES];
              out[@"artwork"] = path;
          }
          NSData *json = [NSJSONSerialization dataWithJSONObject:out options:0 error:nil];
          if (json) {
              fwrite(json.bytes, 1, json.length, stdout);
              fputc('\n', stdout);
              fflush(stdout);
          }
        });
      });
    });
}

static void read_commands(void) {
    char line[256];
    while (fgets(line, sizeof line, stdin)) {
        int n;
        double s;
        if (sscanf(line, "cmd %d", &n) == 1) send_command(n, nil);
        else if (sscanf(line, "seek %lf", &s) == 1 && set_elapsed) set_elapsed(s);
        else if (strncmp(line, "refresh", 7) == 0) emit();
    }
    exit(0);
}

void noren_nowplaying_stream(void) {
    void *h = dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_LAZY);
    if (!h) {
        printf("{\"error\":\"no MediaRemote\"}\n");
        exit(1);
    }
    get_info = (GetInfoFn)dlsym(h, "MRMediaRemoteGetNowPlayingInfo");
    get_pid = (GetPidFn)dlsym(h, "MRMediaRemoteGetNowPlayingApplicationPID");
    get_playing = (GetPlayingFn)dlsym(h, "MRMediaRemoteGetNowPlayingApplicationIsPlaying");
    send_command = (SendCommandFn)dlsym(h, "MRMediaRemoteSendCommand");
    set_elapsed = (SetElapsedFn)dlsym(h, "MRMediaRemoteSetElapsedTime");
    RegisterFn reg = (RegisterFn)dlsym(h, "MRMediaRemoteRegisterForNowPlayingNotifications");
    if (!get_info || !get_pid || !get_playing || !send_command || !reg) {
        printf("{\"error\":\"MediaRemote symbols missing\"}\n");
        exit(1);
    }
    const char *dir = getenv("NOREN_MR_ART_DIR");
    if (dir) art_dir = [NSString stringWithUTF8String:dir];
    queue = dispatch_queue_create("noren.mr", DISPATCH_QUEUE_SERIAL);
    reg(dispatch_get_main_queue());
    for (NSString *name in @[
             @"kMRMediaRemoteNowPlayingInfoDidChangeNotification",
             @"kMRMediaRemoteNowPlayingApplicationIsPlayingDidChangeNotification",
             @"kMRMediaRemoteNowPlayingApplicationDidChangeNotification",
             @"kMRMediaRemoteNowPlayingPlaybackQueueChangedNotification",
         ]) {
        [[NSNotificationCenter defaultCenter] addObserverForName:name
                                                          object:nil
                                                           queue:nil
                                                      usingBlock:^(NSNotification *n) {
                                                        emit();
                                                      }];
    }
    emit();
    [NSThread detachNewThreadWithBlock:^{
      read_commands();
    }];
    CFRunLoopRun();
}
