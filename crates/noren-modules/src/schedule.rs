//! Module timers (NORE-215) and shared data providers (NORE-216).
//!
//! **Timers.** A [`Ticker`] fires every `interval`, optionally aligned to wall-clock multiples
//! of it (a 60 s clock ticks on the minute). It sleeps in short steps against the wall clock,
//! because tokio's monotonic clock stops while the Mac sleeps: after a wake the next tick comes
//! within one step instead of a whole interval late. Steps grow with the interval (the leeway),
//! so a 1 s ticker doesn't wake more often than it fires.
//!
//! **Providers.** Several modules (and several bars) often need the same data: one battery
//! reader for every `battery` instance. [`subscribe`] starts a producer the first time a key is
//! asked for and stops it when the last [`Subscription`] is dropped.

use std::any::Any;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::watch;
use tokio::task::AbortHandle;

/// The longest a ticker sleeps before re-checking the wall clock.
const MAX_STEP: Duration = Duration::from_secs(2);

/// Fires every `interval`; see the module docs.
#[derive(Debug, Clone)]
pub struct Ticker {
    interval: Duration,
    align: bool,
    next: SystemTime,
}

/// A pause switch async code can wait on.
#[derive(Debug, Default)]
pub struct Gate {
    paused: std::sync::atomic::AtomicBool,
    resumed: tokio::sync::Notify,
}

impl Gate {
    pub fn set(&self, paused: bool) {
        self.paused
            .store(paused, std::sync::atomic::Ordering::SeqCst);
        if !paused {
            self.resumed.notify_waiters();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Waits while paused; true if it waited.
    pub async fn wait(&self) -> bool {
        let mut waited = false;
        loop {
            let n = self.resumed.notified();
            if !self.is_paused() {
                return waited;
            }
            waited = true;
            n.await;
        }
    }
}

fn gate() -> &'static Gate {
    static G: std::sync::OnceLock<Gate> = std::sync::OnceLock::new();
    G.get_or_init(Gate::default)
}

static LOW_POWER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Low Power Mode on or off (NORE-454): unaligned tickers then wait twice as long. Aligned ones
/// (the clock) keep their schedule.
pub fn set_low_power(on: bool) {
    LOW_POWER.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The interval a ticker actually waits.
pub fn effective_interval(interval: Duration, align: bool, low_power: bool) -> Duration {
    if low_power && !align {
        interval * 2
    } else {
        interval
    }
}

/// Pauses or resumes polling everywhere (NORE-99): the host pauses while the screen is locked
/// or asleep, or another user is active. Tickers and [`pause_point`]s wait; on resume they run
/// at once.
pub fn set_paused(paused: bool) {
    gate().set(paused);
}

/// Whether polling is paused (for worker threads that can't await).
pub fn paused() -> bool {
    gate().is_paused()
}

/// Waits while polling is paused; returns at once otherwise. True if it waited.
pub async fn pause_point() -> bool {
    gate().wait().await
}

/// The next multiple of `interval` (since the epoch) strictly after `now`.
pub fn next_boundary(now: SystemTime, interval: Duration) -> SystemTime {
    let step = interval.as_nanos().max(1);
    let since = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let next = (since / step + 1) * step;
    UNIX_EPOCH + Duration::from_nanos(next.min(u64::MAX as u128) as u64)
}

impl Ticker {
    /// A ticker whose first tick is immediate.
    pub fn new(interval: Duration, align: bool) -> Self {
        Ticker {
            interval: interval.max(Duration::from_millis(1)),
            align,
            next: SystemTime::now(),
        }
    }

    /// The interval from a module's `interval` option (seconds, fractions allowed), with a
    /// default and a floor (waybar clamps tiny values too).
    pub fn interval_from(config: &serde_json::Value, default_secs: f64) -> Duration {
        let secs = config
            .get("interval")
            .and_then(serde_json::Value::as_f64)
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(default_secs);
        Duration::from_secs_f64(secs.max(0.05))
    }

    fn schedule_after(&mut self, now: SystemTime) {
        self.next = if self.align {
            next_boundary(now, self.interval)
        } else {
            now + effective_interval(
                self.interval,
                false,
                LOW_POWER.load(std::sync::atomic::Ordering::Relaxed),
            )
        };
    }

    /// Waits for the next tick.
    pub async fn tick(&mut self) {
        // Coarser steps for long intervals: the leeway is a tenth of the interval, capped.
        let step = (self.interval / 10).clamp(Duration::from_millis(250), MAX_STEP);
        loop {
            if pause_point().await {
                // Back from a pause: tick now so nothing shows stale values.
                self.schedule_after(SystemTime::now());
                return;
            }
            let now = SystemTime::now();
            match self.next.duration_since(now) {
                Ok(left) if !left.is_zero() => tokio::time::sleep(left.min(step)).await,
                _ => {
                    self.schedule_after(now);
                    return;
                }
            }
        }
    }

    /// Makes the next [`tick`](Self::tick) fire immediately (a refresh request).
    pub fn reset(&mut self) {
        self.next = SystemTime::now();
    }
}

struct Provider<T> {
    rx: watch::Receiver<T>,
    task: AbortHandle,
}

impl<T> Drop for Provider<T> {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A handle on shared data. Clones share the producer; it stops when the last one drops.
pub struct Subscription<T> {
    _provider: Arc<Provider<T>>,
    pub rx: watch::Receiver<T>,
}

impl<T> std::fmt::Debug for Subscription<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Subscription")
    }
}

impl<T> Clone for Subscription<T> {
    fn clone(&self) -> Self {
        Subscription {
            _provider: self._provider.clone(),
            rx: self.rx.clone(),
        }
    }
}

type Registry = Mutex<HashMap<String, Box<dyn Any + Send>>>;

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Subscribes to the data under `key`, starting `producer` (with a sender initialized to
/// `init`) if nobody else is subscribed. Must run inside the tokio runtime.
pub fn subscribe<T, F, Fut>(key: &str, init: T, producer: F) -> Subscription<T>
where
    T: Send + Sync + 'static,
    F: FnOnce(watch::Sender<T>) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = reg
        .get(key)
        .and_then(|b| b.downcast_ref::<Weak<Provider<T>>>())
        .and_then(Weak::upgrade)
    {
        return Subscription {
            rx: p.rx.clone(),
            _provider: p,
        };
    }
    let (tx, rx) = watch::channel(init);
    let task = tokio::spawn(producer(tx)).abort_handle();
    let p = Arc::new(Provider {
        rx: rx.clone(),
        task,
    });
    reg.insert(key.to_string(), Box::new(Arc::downgrade(&p)));
    reg.retain(|_, b| {
        b.downcast_ref::<Weak<Provider<T>>>()
            .is_none_or(|w| w.strong_count() > 0)
    });
    Subscription { _provider: p, rx }
}

/// How many providers are running (for `noren msg state` and tests).
pub fn running_providers() -> usize {
    registry().lock().map(|r| r.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn low_power_stretches_unaligned_tickers() {
        let s = Duration::from_secs(5);
        assert_eq!(effective_interval(s, false, true), Duration::from_secs(10));
        assert_eq!(effective_interval(s, true, true), s, "the clock keeps time");
        assert_eq!(effective_interval(s, false, false), s);
    }

    #[tokio::test]
    async fn gates_hold_until_resumed() {
        // A local gate: the global one would stall other tests' tickers.
        let g = std::sync::Arc::new(Gate::default());
        assert!(!g.wait().await);
        g.set(true);
        let g2 = g.clone();
        let waiter = tokio::spawn(async move { g2.wait().await });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!waiter.is_finished());
        g.set(false);
        let waited = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("resumed at once")
            .unwrap();
        assert!(waited);
    }

    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn boundaries() {
        let t = UNIX_EPOCH + Duration::from_millis(125_400);
        assert_eq!(
            next_boundary(t, Duration::from_secs(60)),
            UNIX_EPOCH + Duration::from_secs(180)
        );
        assert_eq!(
            next_boundary(t, Duration::from_secs(1)),
            UNIX_EPOCH + Duration::from_secs(126)
        );
        let on = UNIX_EPOCH + Duration::from_secs(120);
        assert_eq!(
            next_boundary(on, Duration::from_secs(60)),
            UNIX_EPOCH + Duration::from_secs(180)
        );
    }

    #[test]
    fn interval_option() {
        use serde_json::json;
        assert_eq!(
            Ticker::interval_from(&json!({"interval": 5}), 1.0),
            Duration::from_secs(5)
        );
        assert_eq!(
            Ticker::interval_from(&json!({"interval": 0.5}), 1.0),
            Duration::from_millis(500)
        );
        assert_eq!(
            Ticker::interval_from(&json!({"interval": "once"}), 10.0),
            Duration::from_secs(10)
        );
        assert_eq!(
            Ticker::interval_from(&json!({"interval": -1}), 3.0),
            Duration::from_secs(3)
        );
    }

    #[tokio::test]
    async fn ticker_fires_then_waits() {
        let mut t = Ticker::new(Duration::from_millis(50), false);
        let start = std::time::Instant::now();
        t.tick().await; // immediate
        assert!(start.elapsed() < Duration::from_millis(40));
        t.tick().await;
        assert!(start.elapsed() >= Duration::from_millis(45));
        t.reset();
        let before = std::time::Instant::now();
        t.tick().await;
        assert!(before.elapsed() < Duration::from_millis(40));
    }

    #[tokio::test]
    async fn providers_are_shared_and_stop() {
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        let start = |tx: watch::Sender<u32>| async move {
            STARTS.fetch_add(1, Ordering::SeqCst);
            let mut n = 0;
            loop {
                n += 1;
                let _ = tx.send(n);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let a = subscribe("test/counter", 0u32, start);
        let b = subscribe("test/counter", 0u32, start);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            STARTS.load(Ordering::SeqCst),
            1,
            "second subscriber shares the producer"
        );
        let mut rx = b.rx.clone();
        rx.changed().await.unwrap();
        assert!(*rx.borrow() >= 1);
        drop(a);
        drop(b);
        drop(rx);
        let _c = subscribe("test/counter", 0u32, start);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            STARTS.load(Ordering::SeqCst),
            2,
            "the producer restarts after everyone left"
        );
    }
}
