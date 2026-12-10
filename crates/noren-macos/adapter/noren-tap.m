// System audio capture for `cava` (NORE-363): a global, unmuted, private CoreAudio process tap
// (macOS 14.2+) behind a private aggregate device, delivering float samples to a C callback.
// Needs the "System Audio Recording" permission, which only an app declaring
// NSAudioCaptureUsageDescription may ask for (noren checks before calling).
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#import <Foundation/Foundation.h>
#include <dlfcn.h>

// Looked up at run time: they only exist on macOS 14.2+, and `@available` would need a
// compiler-runtime symbol the Rust linker doesn't provide.
typedef OSStatus (*CreateTapFn)(id, AudioObjectID *);
typedef OSStatus (*DestroyTapFn)(AudioObjectID);

static void *coreaudio(void) {
    static void *h;
    if (!h) h = dlopen("/System/Library/Frameworks/CoreAudio.framework/CoreAudio", RTLD_LAZY);
    return h;
}

typedef void (*noren_tap_cb)(const float *samples, uint32_t frames, uint32_t channels, void *ctx);

static AudioObjectID tap_id = kAudioObjectUnknown;
static AudioObjectID agg_id = kAudioObjectUnknown;
static AudioDeviceIOProcID proc_id = NULL;

void noren_tap_stop(void) {
    if (agg_id != kAudioObjectUnknown) {
        if (proc_id) {
            AudioDeviceStop(agg_id, proc_id);
            AudioDeviceDestroyIOProcID(agg_id, proc_id);
            proc_id = NULL;
        }
        AudioHardwareDestroyAggregateDevice(agg_id);
        agg_id = kAudioObjectUnknown;
    }
    if (tap_id != kAudioObjectUnknown) {
        DestroyTapFn destroy = (DestroyTapFn)dlsym(coreaudio(), "AudioHardwareDestroyProcessTap");
        if (destroy) destroy(tap_id);
        tap_id = kAudioObjectUnknown;
    }
}

// Starts the tap: 0 on success, otherwise an OSStatus (or -1 before macOS 14.2). Writes the
// sample rate and channel count.
int32_t noren_tap_start(noren_tap_cb cb, void *ctx, double *rate, uint32_t *channels) {
    CreateTapFn create = (CreateTapFn)dlsym(coreaudio(), "AudioHardwareCreateProcessTap");
    Class tap_class = NSClassFromString(@"CATapDescription");
    if (create && tap_class) {
        noren_tap_stop();
        id desc = [[tap_class alloc] initStereoGlobalTapButExcludeProcesses:@[]];
        [desc setName:@"noren cava"];
        [desc setPrivate:YES];
        [desc setMuteBehavior:0];  // CATapUnmuted
        OSStatus err = create(desc, &tap_id);
        if (err) return err;

        AudioObjectPropertyAddress fmt_addr = {kAudioTapPropertyFormat, kAudioObjectPropertyScopeGlobal,
                                               kAudioObjectPropertyElementMain};
        AudioStreamBasicDescription asbd = {0};
        UInt32 size = sizeof asbd;
        err = AudioObjectGetPropertyData(tap_id, &fmt_addr, 0, NULL, &size, &asbd);
        if (err) {
            noren_tap_stop();
            return err;
        }
        *rate = asbd.mSampleRate;
        *channels = asbd.mChannelsPerFrame;

        NSDictionary *agg = @{
            @kAudioAggregateDeviceNameKey : @"noren cava",
            @kAudioAggregateDeviceUIDKey : [[NSUUID UUID] UUIDString],
            @kAudioAggregateDeviceIsPrivateKey : @YES,
            @kAudioAggregateDeviceIsStackedKey : @NO,
            @kAudioAggregateDeviceTapAutoStartKey : @YES,
            @kAudioAggregateDeviceTapListKey :
                @[ @{@kAudioSubTapUIDKey : [[desc UUID] UUIDString], @kAudioSubTapDriftCompensationKey : @YES} ],
        };
        err = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)agg, &agg_id);
        if (err) {
            noren_tap_stop();
            return err;
        }
        uint32_t ch = asbd.mChannelsPerFrame ? asbd.mChannelsPerFrame : 2;
        err = AudioDeviceCreateIOProcIDWithBlock(
            &proc_id, agg_id, NULL,
            ^(const AudioTimeStamp *now, const AudioBufferList *in, const AudioTimeStamp *in_time,
              AudioBufferList *out, const AudioTimeStamp *out_time) {
              for (UInt32 b = 0; b < in->mNumberBuffers; b++) {
                  const AudioBuffer *buf = &in->mBuffers[b];
                  uint32_t c = buf->mNumberChannels ? buf->mNumberChannels : ch;
                  cb((const float *)buf->mData, buf->mDataByteSize / (sizeof(float) * c), c, ctx);
              }
            });
        if (err) {
            noren_tap_stop();
            return err;
        }
        err = AudioDeviceStart(agg_id, proc_id);
        if (err) noren_tap_stop();
        return err;
    }
    return -1;
}
