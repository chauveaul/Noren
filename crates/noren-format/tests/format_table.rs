//! Format strings and the output fmt / `std::format` gives for them (waybar 0.16 uses both:
//! `fmt::format` for most modules, `std::vformat` with chrono specs for the clock).
//!
//! Every case renders against the same arguments (see `args`). Each expectation was checked
//! against fmt's documented rules; the comments note the less obvious ones.

use chrono::{FixedOffset, TimeZone};
use noren_format::{locale_from_posix, Args, FormatString, Value};

fn args() -> Args<'static> {
    let at = FixedOffset::east_opt(3600)
        .unwrap()
        .with_ymd_and_hms(2026, 3, 7, 9, 5, 3)
        .unwrap();
    Args::new()
        .positional(Value::Time {
            at,
            zone: Some("CET".into()),
        })
        .arg("icon", "\u{f240}")
        .arg("capacity", 87)
        .arg("volume", 5)
        .arg("used", 3.14259)
        .arg("total", 16.0)
        .arg("percentage", 42)
        .arg("name", "Firefox")
        .arg("title", "Ünïcödé — 日本語")
        .arg("neg", -42)
        .arg("big", 1e20)
        .arg("small", 1.5e-5)
        .arg("zero", 0.0)
        .arg("flag", true)
        .arg("bits", 255)
        .arg("load", 1.5)
        .arg("empty", "")
        .arg("delta", -0.5)
        .arg("inf", f64::INFINITY)
        .arg("nan", f64::NAN)
        .arg("emoji", "🔋")
        .arg("ifname", "en0")
        .arg("ipaddr", "192.168.1.20")
        .arg("cidr", 24)
        .arg("essid", "Home")
        .arg("signalStrength", 70)
        .arg("temperatureC", 48)
        .arg("usage", 12)
        .arg("bandwidthDownBits", "1.2Mb")
        .arg("time", "2:15")
        .arg("w", 6)
        .arg("minus", -3)
}

/// (format, expected output).
const OK: &[(&str, &str)] = &[
    // Literals and escapes.
    ("hello", "hello"),
    ("", ""),
    ("{{}}", "{}"),
    ("{{capacity}}", "{capacity}"),
    ("{{{capacity}}}", "{87}"),
    ("100%", "100%"),
    ("a}}b", "a}b"),
    ("ünï {{ ✓", "ünï { ✓"),
    ("<b>{{</b>", "<b>{</b>"),
    ("%H:%M", "%H:%M"),
    // Named arguments.
    ("{capacity}%", "87%"),
    ("{icon} {capacity}%", "\u{f240} 87%"),
    ("{name}", "Firefox"),
    ("{used}", "3.14259"),
    ("{total}", "16"),
    ("{neg}", "-42"),
    ("{big}", "1e+20"),
    ("{small}", "1.5e-05"),
    ("{zero}", "0"),
    ("{flag}", "true"),
    ("{empty}|", "|"),
    ("{load}", "1.5"),
    ("{delta}", "-0.5"),
    ("{inf}", "inf"),
    ("{nan}", "nan"),
    ("{title}", "Ünïcödé — 日本語"),
    ("{time}", "2:15"),
    ("{capacity}{capacity}", "8787"),
    // Positional and automatic indexing (named arguments count as positional ones).
    ("{}", "2026-03-07 09:05:03"),
    ("{0:%H:%M}", "09:05"),
    ("{1}", "\u{f240}"),
    ("{2}", "87"),
    ("{2}{3}", "875"),
    ("{2}{2}", "8787"),
    ("{:%H}{}", "09\u{f240}"),
    ("{:%H} {} {}", "09 \u{f240} 87"),
    ("{0:%H} {2}", "09 87"),
    ("{2} {capacity}", "87 87"),
    ("{capacity} {:%H}", "87 09"),
    // Integers.
    ("{capacity:3}", " 87"),
    ("{capacity:>3}", " 87"),
    ("{capacity:<4}|", "87  |"),
    ("{capacity:^6}", "  87  "),
    ("{capacity:^5}", " 87  "),
    ("{capacity:*^7}", "**87***"),
    ("{capacity:03}", "087"),
    ("{capacity:05}", "00087"),
    ("{neg:05}", "-0042"),
    ("{capacity:+}", "+87"),
    ("{neg:+}", "-42"),
    ("{capacity: }", " 87"),
    ("{capacity:-}", "87"),
    ("{capacity:2}", "87"),
    ("{capacity:1}", "87"),
    ("{capacity:0}", "87"),
    ("{capacity:>}", "87"),
    ("{capacity:d}", "87"),
    ("{capacity:>5d}", "   87"),
    ("{bits:x}", "ff"),
    ("{bits:X}", "FF"),
    ("{bits:#x}", "0xff"),
    ("{bits:#X}", "0XFF"),
    ("{bits:o}", "377"),
    ("{bits:#o}", "0377"),
    ("{bits:b}", "11111111"),
    ("{bits:#b}", "0b11111111"),
    ("{bits:#B}", "0B11111111"),
    ("{bits:#06x}", "0x00ff"),
    ("{bits:#010b}", "0b11111111"),
    ("{bits:d}", "255"),
    ("{capacity:c}", "W"),
    ("{capacity:>3c}", "  W"),
    // An explicit alignment turns the `0` flag off.
    ("{capacity:<05}", "87   "),
    ("{capacity:>05}", "   87"),
    ("{neg:x}", "-2a"),
    ("{neg:#x}", "-0x2a"),
    ("{neg:+#x}", "-0x2a"),
    ("{capacity:>+5}", "  +87"),
    ("{capacity:+05}", "+0087"),
    ("{capacity: 05}", " 0087"),
    ("{capacity:x<5}", "87xxx"),
    ("{capacity:🙂>4}", "🙂🙂87"),
    ("{capacity:0>4}", "0087"),
    ("{capacity:{volume}}", "   87"),
    ("{capacity:{w}}", "    87"),
    ("{capacity:<{w}}|", "87    |"),
    ("{2:>{3}}", "   87"),
    ("{zero:.0f}", "0"),
    ("{usage}%", "12%"),
    ("{usage:>3}%", " 12%"),
    ("{usage:2}%", "12%"),
    ("{volume:3}%", "  5%"),
    ("{volume:02}%", "05%"),
    ("{volume:<3}%", "5  %"),
    // Booleans format as strings, or as 0/1 with an integer type.
    ("{flag:d}", "1"),
    ("{flag:6}|", "true  |"),
    ("{flag:>6}", "  true"),
    ("{flag:s}", "true"),
    ("{flag:x}", "1"),
    // Floats.
    ("{used:.1f}", "3.1"),
    ("{used:0.1f}", "3.1"),
    ("{used:.2f}", "3.14"),
    ("{used:.0f}", "3"),
    ("{used:f}", "3.142590"),
    ("{used:F}", "3.142590"),
    ("{used:6.2f}", "  3.14"),
    ("{used:<6.2f}|", "3.14  |"),
    ("{used:^8.2f}", "  3.14  "),
    ("{used:06.2f}", "003.14"),
    ("{used:+.1f}", "+3.1"),
    ("{used: .1f}", " 3.1"),
    ("{total:.1f}", "16.0"),
    ("{total:.0f}", "16"),
    ("{total:0.1f}G", "16.0G"),
    ("{load:.0f}", "2"),
    ("{load:.1f}", "1.5"),
    ("{load:5.1f}", "  1.5"),
    // A precision without a type means "general" with that many significant digits.
    ("{used:.3}", "3.14"),
    ("{used:.1}", "3"),
    ("{total:.1}", "2e+01"),
    ("{total:.2}", "16"),
    ("{load:.1}", "2"),
    ("{small:.2}", "1.5e-05"),
    ("{used:e}", "3.142590e+00"),
    ("{used:.2e}", "3.14e+00"),
    ("{used:.0e}", "3e+00"),
    ("{used:E}", "3.142590E+00"),
    ("{big:e}", "1.000000e+20"),
    ("{small:e}", "1.500000e-05"),
    ("{total:e}", "1.600000e+01"),
    ("{used:g}", "3.14259"),
    ("{total:g}", "16"),
    ("{big:g}", "1e+20"),
    ("{small:g}", "1.5e-05"),
    ("{used:G}", "3.14259"),
    ("{big:G}", "1E+20"),
    ("{total:#g}", "16.0000"),
    ("{used:.3g}", "3.14"),
    ("{used:8}", " 3.14259"),
    ("{used:<8}|", "3.14259 |"),
    ("{used:08}", "03.14259"),
    ("{zero:.2f}", "0.00"),
    ("{zero:e}", "0.000000e+00"),
    ("{zero:g}", "0"),
    ("{small:.2f}", "0.00"),
    ("{small:f}", "0.000015"),
    ("{big:.0f}", "100000000000000000000"),
    ("{delta:.0f}", "-0"),
    ("{delta:+.1f}", "-0.5"),
    ("{delta:08.2f}", "-0000.50"),
    ("{delta:>8.2f}", "   -0.50"),
    ("{delta:e}", "-5.000000e-01"),
    ("{inf:05}", "  inf"),
    ("{inf:+}", "+inf"),
    ("{inf:F}", "INF"),
    ("{nan:>5}", "  nan"),
    ("{nan:G}", "NAN"),
    ("{used:#.0f}", "3."),
    ("{used:#.0e}", "3.e+00"),
    ("{used:{w}.2f}", "  3.14"),
    ("{used:.{volume}f}", "3.14259"),
    // Strings. Widths count fmt's columns: wide CJK and emoji take two.
    ("{name:10}|", "Firefox   |"),
    ("{name:>10}", "   Firefox"),
    ("{name:^11}", "  Firefox  "),
    ("{name:^10}", " Firefox  "),
    ("{name:.3}", "Fir"),
    ("{name:>5.3}", "  Fir"),
    ("{name:.0}|", "|"),
    ("{name:.20}", "Firefox"),
    ("{name:s}", "Firefox"),
    ("{name:-^11}", "--Firefox--"),
    ("{name:.{volume}}", "Firef"),
    ("{name:3}", "Firefox"),
    ("{title:.3}", "Ünï"),
    ("{title:20}|", "Ünïcödé — 日本語    |"),
    ("{title:>17}", " Ünïcödé — 日本語"),
    ("{title:.11}", "Ünïcödé — 日"),
    ("{icon:3}|", "\u{f240}  |"),
    ("{emoji:4}|", "🔋  |"),
    ("{emoji:>3}", " 🔋"),
    ("{empty:3}|", "   |"),
    ("{empty:>3}|", "   |"),
    // Chrono specs on the time argument.
    ("{:%H:%M}", "09:05"),
    ("{:%H:%M:%S}", "09:05:03"),
    ("{:%Y-%m-%d}", "2026-03-07"),
    ("{:%a %b %d}", "Sat Mar 07"),
    ("{:%A, %B %e}", "Saturday, March  7"),
    ("{:%I:%M %p}", "09:05 AM"),
    ("{:%R}", "09:05"),
    ("{:%T}", "09:05:03"),
    ("{:%D}", "03/07/26"),
    ("{:%F}", "2026-03-07"),
    ("{:%j}", "066"),
    ("{:%u}", "6"),
    ("{:%w}", "6"),
    ("{:%y}", "26"),
    ("{:%z}", "+0100"),
    ("{:%Z}", "CET"),
    ("{:%%}", "%"),
    ("{:%H%%}", "09%"),
    ("{:%U}", "09"),
    ("{:%V}", "10"),
    ("{:%G}", "2026"),
    ("{:%C}", "20"),
    ("{:%h}", "Mar"),
    ("{:%M}", "05"),
    ("{:%S}", "03"),
    ("{:%-d}", "7"),
    ("{:%OH}", "09"),
    ("{:%Ey}", "26"),
    ("{:>8%H:%M}", "   09:05"),
    ("{:*<7%H}", "09*****"),
    ("{:^9%H:%M}", "  09:05  "),
    ("{:L%A}", "Saturday"),
    ("{:%H} {capacity}%", "09 87%"),
    ("<b>{:%H}</b>", "<b>09</b>"),
    ("{:%H:%M  %b %Y}", "09:05  Mar 2026"),
    ("{:L%Y - %b %d %A %R:%S}", "2026 - Mar 07 Saturday 09:05:03"),
    ("{:%a %d %B %Y}", "Sat 07 March 2026"),
    ("{:%d/%m}", "07/03"),
    ("{0:%H}h{0:%M}", "09h05"),
    ("{:20}|", "2026-03-07 09:05:03 |"),
    ("{:>20}|", " 2026-03-07 09:05:03|"),
    // Real-world waybar formats.
    ("{percentage}% {icon}", "42% \u{f240}"),
    ("{ifname}: {ipaddr}/{cidr}", "en0: 192.168.1.20/24"),
    ("{essid} ({signalStrength}%) ", "Home (70%) "),
    ("{temperatureC}°C {icon}", "48°C \u{f240}"),
    ("{usage}% ", "12% "),
    ("{used:0.1f}G/{total:0.1f}G ", "3.1G/16.0G "),
    ("{bandwidthDownBits:>}", "1.2Mb"),
    (
        "<span color='#f38ba8'>{icon}</span> {volume}%",
        "<span color='#f38ba8'>\u{f240}</span> 5%",
    ),
    ("{capacity}% {time}", "87% 2:15"),
    ("{icon}  {capacity}% - {time}", "\u{f240}  87% - 2:15"),
    ("{capacity}% ", "87% "),
    ("{volume}% {icon} ", "5% \u{f240} "),
    ("{:%a %b %d %H:%M}", "Sat Mar 07 09:05"),
    (
        "<tt><small>{:%Y-%m-%d}</small></tt>",
        "<tt><small>2026-03-07</small></tt>",
    ),
    ("{essid:.10}", "Home"),
    ("{signalStrength:>3}%", " 70%"),
    ("{usage:2}%", "12%"),
    ("{used:.1f}/{total:.1f}", "3.1/16.0"),
];

/// Formats fmt rejects (syntax, missing arguments, or a spec that doesn't fit the value).
const ERR: &[&str] = &[
    "{",
    "}",
    "{capacity",
    "{capacity:",
    "{ capacity}",
    "{capacity }",
    "{-1}",
    "{01}",
    "{9a}",
    "{capacity:10.}",
    "{capacity:<<<}",
    "{capacity:.2}",
    "{capacity:f}",
    "{capacity:s}",
    "{capacity:%H}",
    "{capacity:{}}",
    "{capacity:{nope}}",
    "{capacity:{name}}",
    "{capacity:{minus}}",
    "{capacity:+c}",
    "{capacity:q}",
    "{capacity:dd}",
    "{} {2}",
    "{2} {}",
    "{99}",
    "{nope}",
    "{_x}",
    "{}}",
    "{{}",
    "{used:d}",
    "{used:x}",
    "{used:s}",
    "{name:d}",
    "{name:+}",
    "{name:#}",
    "{name:05}",
    "{name:f}",
    "{name:%H}",
    "{:d}",
    "{:+}",
    "{:%}",
    "{:%H %}",
    "{:H%M}",
    "{flag:f}",
    // The second automatic index is `icon`, which is not a time.
    "{:%H}h{:%M}",
];

#[test]
fn table() {
    let args = args();
    let mut failures = vec![];
    for (fmt, want) in OK {
        match FormatString::parse(fmt).and_then(|f| f.try_render(&args)) {
            Ok(got) if got == *want => {}
            Ok(got) => failures.push(format!("{fmt:?}: got {got:?}, want {want:?}")),
            Err(e) => failures.push(format!("{fmt:?}: error {e}, want {want:?}")),
        }
    }
    for fmt in ERR {
        if let Ok(got) = FormatString::parse(fmt).and_then(|f| f.try_render(&args)) {
            failures.push(format!("{fmt:?}: got {got:?}, want an error"));
        }
        // The error policy: the string shows as itself.
        assert_eq!(FormatString::new(fmt).render(&args), *fmt);
    }
    assert!(
        OK.len() + ERR.len() >= 200,
        "{} cases",
        OK.len() + ERR.len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn localized_names() {
    let fr = locale_from_posix("fr_FR.UTF-8");
    assert!(fr.is_some());
    let args = args().locale(fr);
    let render = |s: &str| FormatString::parse(s).unwrap().render(&args);
    assert_eq!(render("{:L%A %d %B}"), "samedi 07 mars");
    // Without `L`, chrono specs stay in the C locale.
    assert_eq!(render("{:%A}"), "Saturday");
    let de = args.clone().locale(locale_from_posix("de_DE"));
    assert_eq!(FormatString::parse("{:L%a}").unwrap().render(&de), "Sa");
}
