//! `network` (NORE-299), after waybar's `modules/network.cpp`, reading interfaces, counters,
//! SCDynamicStore and CoreWLAN through `noren_macos::net`.
//!
//! The interface is `interface` (a glob like `en*`) or the system's primary one. States, as in
//! waybar: `disconnected` (no interface or no carrier), `disabled` (Wi-Fi powered off),
//! `linked` (carrier, no address), `ethernet` (no ESSID), `wifi`.
//!
//! macOS hides the SSID from apps without Location authorization. Then `{essid}` is
//! `essid-fallback` (default `Wi-Fi`) and the module gets `.essid-unavailable`; noren's
//! `essid-map` names networks by the gateway's MAC address instead. noren also adds `.vpn`
//! and `{vpn}` when a tunnel interface (`utun`, `ipsec`, `ppp`, `wg`) carries an address.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use noren_format::{Args, FormatString, Pow};
use noren_macos::net::{Interface, Wifi};
use serde_json::{Map, Value};

use crate::label::{LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module, TooltipContent};
use crate::schedule::Ticker;

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Network(Config::from(config)))
}

/// Everything read at one update.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub interfaces: Vec<Interface>,
    pub counters: HashMap<String, (u64, u64)>,
    /// SCDynamicStore values by key.
    pub store: Map<String, Value>,
    pub wifi: Option<Wifi>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Family {
    V4,
    V6,
    Both,
}

struct Config {
    label: LabelConfig,
    raw: Value,
    interface: Option<String>,
    family: Family,
    interval: Duration,
    essid_fallback: String,
    essid_map: HashMap<String, String>,
}

impl From<&Value> for Config {
    fn from(c: &Value) -> Self {
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        Config {
            label: LabelConfig::from_config(c, "{ifname}", false),
            raw: c.clone(),
            interface: s("interface"),
            family: match s("family").as_deref() {
                Some("ipv6") => Family::V6,
                Some("ipv4_6") => Family::Both,
                _ => Family::V4,
            },
            interval: Ticker::interval_from(c, 60.0),
            essid_fallback: s("essid-fallback").unwrap_or_else(|| "Wi-Fi".into()),
            essid_map: c
                .get("essid-map")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.to_lowercase(), v.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// Shell-style `*` and `?` matching (waybar's `wildcardMatch`).
pub fn glob(pattern: &str, s: &str) -> bool {
    fn go(p: &[char], s: &[char]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], s) || (!s.is_empty() && go(p, &s[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &s[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = s.chars().collect();
    go(&p, &s)
}

/// What the module shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    pub state: &'static str,
    pub ifname: String,
    pub ipaddr: String,
    pub ipaddr6: String,
    pub netmask: String,
    pub netmask6: String,
    pub cidr: u32,
    pub cidr6: u32,
    pub gwaddr: String,
    pub essid: String,
    pub essid_unavailable: bool,
    pub bssid: String,
    pub signal_dbm: i64,
    pub signal: u8,
    pub signal_app: &'static str,
    /// GHz.
    pub frequency: f64,
    /// Mbit/s.
    pub link_speed: f64,
    pub vpn: Option<String>,
}

fn is_tunnel(name: &str) -> bool {
    ["utun", "ipsec", "ppp", "wg", "tun", "tap"]
        .iter()
        .any(|p| name.starts_with(p))
}

fn global_v6(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V6(v6) => !v6.is_loopback() && (v6.segments()[0] & 0xffc0) != 0xfe80,
        IpAddr::V4(_) => false,
    }
}

/// waybar's state machine over a snapshot. `gateway_name` resolves `essid-map`.
pub fn analyze(
    snap: &Snapshot,
    interface: Option<&str>,
    essid_fallback: &str,
    gateway_name: Option<&str>,
) -> Info {
    let global = |k: &str, field: &str| {
        snap.store
            .get(&format!("State:/Network/Global/{k}"))
            .and_then(|v| v.get(field))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let primary = global("IPv4", "PrimaryInterface").or_else(|| global("IPv6", "PrimaryInterface"));
    let iface = match interface {
        Some(pat) => {
            let matching: Vec<&Interface> = snap
                .interfaces
                .iter()
                .filter(|i| glob(pat, &i.name))
                .collect();
            matching
                .iter()
                .find(|i| i.up && i.running && !i.addrs.is_empty())
                .or_else(|| matching.first())
                .copied()
        }
        None => primary
            .as_deref()
            .and_then(|p| snap.interfaces.iter().find(|i| i.name == p)),
    };
    let wifi = snap.wifi.as_ref();
    let vpn = snap
        .interfaces
        .iter()
        .find(|i| {
            is_tunnel(&i.name) && i.up && i.addrs.iter().any(|a| a.ip.is_ipv4() || global_v6(&a.ip))
        })
        .map(|i| i.name.clone());
    let mut info = Info {
        vpn,
        ..Default::default()
    };
    let wifi_off = wifi.is_some_and(|w| !w.power_on);
    let Some(iface) = iface else {
        info.state = if wifi_off { "disabled" } else { "disconnected" };
        return info;
    };
    info.ifname = iface.name.clone();
    let is_wifi = wifi.is_some_and(|w| w.ifname == iface.name);
    let link_active = snap
        .store
        .get(&format!("State:/Network/Interface/{}/Link", iface.name))
        .and_then(|l| l.get("Active"))
        .and_then(Value::as_bool);
    let carrier = iface.up && link_active.unwrap_or(iface.running);
    if !carrier {
        info.state = if is_wifi && wifi_off {
            "disabled"
        } else {
            "disconnected"
        };
        return info;
    }
    let v4 = iface.addrs.iter().find(|a| a.ip.is_ipv4());
    let v6 = iface
        .addrs
        .iter()
        .find(|a| global_v6(&a.ip))
        .or_else(|| iface.addrs.iter().find(|a| a.ip.is_ipv6()));
    if let Some(a) = v4 {
        info.ipaddr = a.ip.to_string();
        info.netmask = a.netmask.map(|m| m.to_string()).unwrap_or_default();
        info.cidr = a.prefix();
    }
    if let Some(a) = v6 {
        info.ipaddr6 = a.ip.to_string();
        info.netmask6 = a.netmask.map(|m| m.to_string()).unwrap_or_default();
        info.cidr6 = a.prefix();
    }
    if primary.as_deref() == Some(iface.name.as_str()) {
        info.gwaddr = global("IPv4", "Router")
            .or_else(|| global("IPv6", "Router"))
            .unwrap_or_default();
    }
    if let Some(w) = wifi.filter(|w| is_wifi && w.power_on && (w.rssi != 0 || w.ssid.is_some())) {
        info.essid = match (&w.ssid, gateway_name) {
            (Some(s), _) => s.clone(),
            (None, Some(n)) => n.to_string(),
            (None, None) => {
                info.essid_unavailable = true;
                essid_fallback.to_string()
            }
        };
        info.bssid = w.bssid.clone().unwrap_or_default();
        // nmcli's formula, as waybar uses.
        let dbm = w.rssi.clamp(-90, -20);
        info.signal_dbm = dbm;
        info.signal = (100.0 - 70.0 * ((-20.0 - dbm as f64) / 70.0)) as u8;
        info.signal_app = match dbm {
            d if d >= -50 => "Great Connectivity",
            d if d >= -60 => "Good Connectivity",
            d if d >= -67 => "Streaming",
            d if d >= -70 => "Web Surfing",
            d if d >= -80 => "Basic Connectivity",
            _ => "Poor Connectivity",
        };
        info.frequency = w.frequency / 1000.0;
        info.link_speed = w.tx_rate;
    }
    info.state = if info.ipaddr.is_empty() && info.ipaddr6.is_empty() {
        "linked"
    } else if info.essid.is_empty() {
        "ethernet"
    } else {
        "wifi"
    };
    info
}

/// Bytes per second over the last sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rates {
    pub down: f64,
    pub up: f64,
}

/// waybar's bandwidth sampling: a new sample only when half an interval has passed, so
/// event-driven updates don't eat the delta.
#[derive(Debug, Default)]
struct Bandwidth {
    last: Option<(Instant, String, u64, u64)>,
    rates: Rates,
}

impl Bandwidth {
    fn sample(
        &mut self,
        now: Instant,
        ifname: &str,
        counters: Option<(u64, u64)>,
        interval: Duration,
    ) -> Rates {
        let Some((rx, tx)) = counters else {
            self.last = None;
            self.rates = Rates::default();
            return self.rates;
        };
        match &self.last {
            Some((t, name, prx, ptx)) if name == ifname => {
                let elapsed = now.duration_since(*t).as_secs_f64();
                if elapsed < interval.as_secs_f64() * 0.5 {
                    return self.rates;
                }
                self.rates = Rates {
                    down: rx.saturating_sub(*prx) as f64 / elapsed.max(1e-3),
                    up: tx.saturating_sub(*ptx) as f64 / elapsed.max(1e-3),
                };
            }
            _ => self.rates = Rates::default(),
        }
        self.last = Some((now, ifname.to_string(), rx, tx));
        self.rates
    }
}

fn render(cfg: &Config, st: &LabelState, info: &Info, rates: Rates) -> Content {
    let ip = match cfg.family {
        Family::V4 => info.ipaddr.clone(),
        Family::V6 => info.ipaddr6.clone(),
        Family::Both => format!("{}\n{}", info.ipaddr, info.ipaddr6),
    };
    let threshold = cfg.label.states.state(info.signal as f64);
    let icon = cfg
        .label
        .icons
        .get_any(Some(info.signal as f64), std::iter::once(info.state), 100);
    let pow = |v: f64, unit: &str| Pow::new(v as i64, unit, false);
    let compact = |v: f64| Pow {
        min_pow_for_decimal: 2,
        ..Pow::new(v as i64, "B", false)
    };
    let args = Args::new()
        .arg("essid", info.essid.as_str())
        .arg("bssid", info.bssid.as_str())
        .arg("signaldBm", info.signal_dbm)
        .arg("signalStrength", info.signal)
        .arg("signalStrengthApp", info.signal_app)
        .arg("ifname", info.ifname.as_str())
        .arg("netmask", info.netmask.as_str())
        .arg("netmask6", info.netmask6.as_str())
        .arg("ipaddr", ip)
        .arg("gwaddr", info.gwaddr.as_str())
        .arg("cidr", info.cidr)
        .arg("cidr6", info.cidr6)
        .arg("frequency", format!("{:.1}", info.frequency))
        .arg("icon", icon)
        .arg("bandwidthDownBits", pow(rates.down * 8.0, "b/s"))
        .arg("bandwidthUpBits", pow(rates.up * 8.0, "b/s"))
        .arg(
            "bandwidthTotalBits",
            pow((rates.up + rates.down) * 8.0, "b/s"),
        )
        .arg("bandwidthDownOctets", pow(rates.down, "o/s"))
        .arg("bandwidthUpOctets", pow(rates.up, "o/s"))
        .arg("bandwidthTotalOctets", pow(rates.up + rates.down, "o/s"))
        .arg("bandwidthDownBytes", pow(rates.down, "B/s"))
        .arg("bandwidthUpBytes", pow(rates.up, "B/s"))
        .arg("bandwidthDownBytesCompact", compact(rates.down))
        .arg("bandwidthUpBytesCompact", compact(rates.up))
        .arg("bandwidthTotalBytes", pow(rates.up + rates.down, "B/s"))
        .arg("rxBitrate", pow(0.0, "b/s"))
        .arg("txBitrate", pow(info.link_speed * 1e6, "b/s"))
        .arg(
            "linkSpeed",
            Pow {
                skip_decimal: true,
                ..Pow::new((info.link_speed * 1e6) as i64, "b/s", false)
            },
        )
        .arg("vpn", info.vpn.clone().unwrap_or_default());
    let get = |k: String| {
        cfg.raw
            .get(&k)
            .and_then(Value::as_str)
            .map(FormatString::new)
    };
    let tooltip_format = threshold
        .and_then(|t| get(format!("tooltip-format-{}-{t}", info.state)))
        .or_else(|| get(format!("tooltip-format-{}", info.state)))
        .or_else(|| get("tooltip-format".into()));
    let tooltip_text = tooltip_format.map(|f| f.render(&args));
    let mut extra = vec![];
    if info.vpn.is_some() {
        extra.push("vpn".to_string());
    }
    if info.essid_unavailable {
        // macOS hides the SSID without Location (NORE-112).
        extra.push("essid-unavailable".to_string());
        extra.push("no-permission".to_string());
    }
    let mut c = st.render(
        &cfg.label,
        Render {
            args,
            status: Some(info.state),
            state_value: Some(info.signal as f64),
            classes: extra,
            ..Default::default()
        },
    );
    c.tooltip = cfg
        .label
        .tooltip
        .then(|| tooltip_text.unwrap_or_else(|| c.text.clone()))
        .filter(|t| !t.is_empty())
        .map(|text| TooltipContent { text, markup: true });
    c
}

fn snapshot() -> Snapshot {
    let interfaces = noren_macos::net::interfaces();
    let mut keys = vec![
        "State:/Network/Global/IPv4".to_string(),
        "State:/Network/Global/IPv6".to_string(),
    ];
    keys.extend(
        interfaces
            .iter()
            .map(|i| format!("State:/Network/Interface/{}/Link", i.name)),
    );
    Snapshot {
        counters: noren_macos::net::counters(),
        store: noren_macos::net::store_values(&keys),
        wifi: noren_macos::net::wifi(),
        interfaces,
    }
}

/// The gateway's MAC address from the ARP table, for `essid-map`.
fn gateway_mac(router: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/arp")
        .args(["-n", router])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mac = text
        .split_whitespace()
        .find(|w| w.matches(':').count() == 5)?;
    // arp drops leading zeros (`0:1a:…`); normalize to two digits.
    Some(
        mac.split(':')
            .map(|p| format!("{:0>2}", p.to_lowercase()))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

struct Network(Config);

impl Module for Network {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = LabelState::default();
            let mut bw = Bandwidth::default();
            let mut ticker = Ticker::new(cfg.interval, false);
            let mut macs: HashMap<String, Option<String>> = HashMap::new();
            let (tx, mut changes) = tokio::sync::mpsc::unbounded_channel();
            let _sub = noren_macos::net::on_change(move || {
                let _ = tx.send(());
            });
            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    Some(()) = changes.recv() => {
                        // Changes come in bursts (address, then router, then link).
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        while changes.try_recv().is_ok() {}
                    }
                    cmd = ctx.commands.recv() => match cmd {
                        None => return,
                        Some(Command::Event { name, .. }) => if !st.handle_event(&cfg.label, &name) { continue },
                        Some(Command::Refresh) => {}
                        Some(_) => continue,
                    },
                }
                let snap = tokio::task::spawn_blocking(snapshot)
                    .await
                    .unwrap_or_default();
                let mut info = analyze(&snap, cfg.interface.as_deref(), &cfg.essid_fallback, None);
                if info.essid_unavailable && !cfg.essid_map.is_empty() && !info.gwaddr.is_empty() {
                    let gw = info.gwaddr.clone();
                    let mac = match macs.get(&gw) {
                        Some(m) => m.clone(),
                        None => {
                            let g = gw.clone();
                            let m = tokio::task::spawn_blocking(move || gateway_mac(&g))
                                .await
                                .ok()
                                .flatten();
                            macs.insert(gw, m.clone());
                            m
                        }
                    };
                    if let Some(name) = mac.and_then(|m| cfg.essid_map.get(&m)) {
                        info = analyze(
                            &snap,
                            cfg.interface.as_deref(),
                            &cfg.essid_fallback,
                            Some(name),
                        );
                    }
                }
                let counters = snap.counters.get(&info.ifname).copied();
                let rates = bw.sample(Instant::now(), &info.ifname, counters, cfg.interval);
                ctx.publish(render(&cfg, &st, &info, rates));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noren_macos::net::Addr;
    use serde_json::json;

    fn iface(name: &str, addrs: &[(&str, &str)]) -> Interface {
        Interface {
            name: name.into(),
            up: true,
            running: true,
            addrs: addrs
                .iter()
                .map(|(ip, mask)| Addr {
                    ip: ip.parse().unwrap(),
                    netmask: Some(mask.parse().unwrap()),
                })
                .collect(),
        }
    }

    fn wifi_snapshot(ssid: Option<&str>) -> Snapshot {
        let mut store = Map::new();
        store.insert(
            "State:/Network/Global/IPv4".into(),
            json!({"PrimaryInterface": "en0", "Router": "192.168.1.1"}),
        );
        store.insert(
            "State:/Network/Interface/en0/Link".into(),
            json!({"Active": true}),
        );
        Snapshot {
            interfaces: vec![
                iface("lo0", &[("127.0.0.1", "255.0.0.0")]),
                iface(
                    "en0",
                    &[
                        ("fe80::1", "ffff:ffff:ffff:ffff::"),
                        ("192.168.1.20", "255.255.255.0"),
                        ("2001:db8::5", "ffff:ffff:ffff:ffff::"),
                    ],
                ),
                iface("utun3", &[("fe80::2", "ffff:ffff:ffff:ffff::")]),
            ],
            counters: HashMap::from([("en0".into(), (1_000_000, 200_000))]),
            store,
            wifi: Some(Wifi {
                ifname: "en0".into(),
                power_on: true,
                ssid: ssid.map(str::to_owned),
                bssid: Some("aa:bb:cc:dd:ee:ff".into()),
                rssi: -55,
                noise: -90,
                tx_rate: 866.0,
                channel: 36,
                frequency: 5180.0,
            }),
        }
    }

    #[test]
    fn wifi_state_and_placeholders() {
        let info = analyze(&wifi_snapshot(Some("Home")), None, "Wi-Fi", None);
        assert_eq!(info.state, "wifi");
        assert_eq!(
            (info.ifname.as_str(), info.ipaddr.as_str(), info.cidr),
            ("en0", "192.168.1.20", 24)
        );
        assert_eq!(info.ipaddr6, "2001:db8::5");
        assert_eq!(info.gwaddr, "192.168.1.1");
        assert_eq!((info.signal_dbm, info.signal), (-55, 65));
        assert_eq!(info.signal_app, "Good Connectivity");
        assert_eq!(info.vpn, None, "a link-local utun (iCloud) isn't a VPN");

        let cfg = Config::from(&json!({
            "format-wifi": "{icon} {essid} {signalStrength}% {frequency}GHz",
            "format-icons": {"wifi": ["w0", "w1", "w2"]},
            "tooltip-format-wifi": "{ifname} {ipaddr}/{cidr} via {gwaddr} {bandwidthDownBits}",
        }));
        let rates = Rates {
            down: 125_000.0,
            up: 0.0,
        };
        let c = render(&cfg, &LabelState::default(), &info, rates);
        assert_eq!(c.text, "w1 Home 65% 5.2GHz");
        assert_eq!(c.classes, ["wifi"]);
        assert_eq!(
            c.tooltip.unwrap().text,
            "en0 192.168.1.20/24 via 192.168.1.1 1.0Mb/s"
        );
    }

    #[test]
    fn hidden_ssid_and_essid_map() {
        let info = analyze(&wifi_snapshot(None), None, "Wi-Fi", None);
        assert_eq!(
            (info.state, info.essid.as_str(), info.essid_unavailable),
            ("wifi", "Wi-Fi", true)
        );
        let c = render(
            &Config::from(&json!({"format-wifi": "{essid}"})),
            &LabelState::default(),
            &info,
            Rates::default(),
        );
        assert!(c.classes.contains(&"essid-unavailable".to_string()));
        let named = analyze(&wifi_snapshot(None), None, "Wi-Fi", Some("Home"));
        assert_eq!(
            (named.essid.as_str(), named.essid_unavailable),
            ("Home", false)
        );
    }

    #[test]
    fn states() {
        // Ethernet: no Wi-Fi on the interface.
        let mut s = wifi_snapshot(Some("Home"));
        s.wifi.as_mut().unwrap().ifname = "en1".into();
        assert_eq!(analyze(&s, None, "Wi-Fi", None).state, "ethernet");
        // Linked: carrier without addresses.
        let mut s = wifi_snapshot(Some("Home"));
        s.interfaces[1].addrs.clear();
        assert_eq!(analyze(&s, Some("en0"), "Wi-Fi", None).state, "linked");
        // Disconnected: link down.
        let mut s = wifi_snapshot(Some("Home"));
        s.store.insert(
            "State:/Network/Interface/en0/Link".into(),
            json!({"Active": false}),
        );
        assert_eq!(analyze(&s, None, "Wi-Fi", None).state, "disconnected");
        // Disabled: Wi-Fi off, no primary interface.
        let mut s = wifi_snapshot(None);
        s.store.clear();
        s.wifi.as_mut().unwrap().power_on = false;
        assert_eq!(analyze(&s, None, "Wi-Fi", None).state, "disabled");
        // A VPN tunnel with an IPv4 address.
        let mut s = wifi_snapshot(Some("Home"));
        s.interfaces
            .push(iface("utun4", &[("10.8.0.2", "255.255.255.0")]));
        let info = analyze(&s, None, "Wi-Fi", None);
        assert_eq!(info.vpn.as_deref(), Some("utun4"));
        let c = render(
            &Config::from(&json!({"format": "{vpn}"})),
            &LabelState::default(),
            &info,
            Rates::default(),
        );
        assert!(c.classes.contains(&"vpn".to_string()));
        // Interface globs.
        assert!(glob("en*", "en0") && glob("e?0", "en0") && !glob("en*", "utun0"));
        let s = wifi_snapshot(Some("Home"));
        assert_eq!(analyze(&s, Some("lo*"), "Wi-Fi", None).ifname, "lo0");
        assert_eq!(
            analyze(&s, Some("bridge*"), "Wi-Fi", None).state,
            "disconnected"
        );
    }

    #[test]
    fn bandwidth_sampling() {
        let t0 = Instant::now();
        let iv = Duration::from_secs(10);
        let mut bw = Bandwidth::default();
        assert_eq!(bw.sample(t0, "en0", Some((0, 0)), iv), Rates::default());
        let r = bw.sample(
            t0 + Duration::from_secs(10),
            "en0",
            Some((10_000, 5_000)),
            iv,
        );
        assert_eq!(
            r,
            Rates {
                down: 1000.0,
                up: 500.0
            }
        );
        // Too soon: the previous rate stays.
        let r = bw.sample(
            t0 + Duration::from_secs(12),
            "en0",
            Some((99_999, 99_999)),
            iv,
        );
        assert_eq!(r.down, 1000.0);
        // Switching interfaces starts over.
        assert_eq!(
            bw.sample(t0 + Duration::from_secs(30), "en1", Some((5, 5)), iv),
            Rates::default()
        );
        let cfg = Config::from(
            &json!({"format": "{bandwidthDownBytes} {bandwidthUpOctets:>} {linkSpeed}"}),
        );
        let info = Info {
            state: "ethernet",
            link_speed: 1000.0,
            ..Default::default()
        };
        let c = render(
            &cfg,
            &LabelState::default(),
            &info,
            Rates {
                down: 1500.0,
                up: 20.0,
            },
        );
        assert_eq!(c.text, "1.5kB/s   20.0o/s 1Gb/s");
    }
}
