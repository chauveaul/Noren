//! `clock` (NORE-284), after waybar's `modules/clock.cpp`.
//!
//! The time is formatted with chrono specs (`{:%H:%M}`, `{:L%A}`) in the module's time zone,
//! ticking on wall-clock boundaries. `tooltip-format` can hold `{calendar}`, `{tz_list}` and
//! `{ordinal_date}`. The calendar is laid out exactly as waybar does (20-column months,
//! `{today}` substitution, week numbers padded to the template's width); [`calendar`] is pure
//! and golden-tested. `actions` take `mode`, `shift_up`, `shift_down`, `shift_reset`, `tz_up`,
//! `tz_down` and `exec <command>`.
//!
//! Time zones come from the system tz database through jiff. The local zone is looked up on
//! every tick (`TZ`, then `/etc/localtime`), so a zone change shows at the next refresh; the
//! host sends one on wake and on the system's time-zone and clock-change notifications.

use chrono::{Datelike, Months, NaiveDate, Weekday};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use noren_format::{locale_from_posix, Args, FormatString, Locale};
use serde_json::Value;

use crate::label::{LabelConfig, LabelState, Render};
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};
use crate::schedule::Ticker;
use crate::time::{local_zone, Moment};

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Clock(Config::from(config)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WeeksPos {
    Hidden,
    Left,
    Right,
}

/// `calendar` options.
#[derive(Debug, Clone)]
pub struct CalendarConfig {
    pub year_mode: bool,
    pub mon_cols: u32,
    pub weeks_pos: WeeksPos,
    pub months: String,
    pub weekdays: String,
    pub days: String,
    pub today: String,
    /// The week number template, with `{}` already replaced by `{:%V}`, `{:%W}` or `{:%U}`.
    pub weeks: String,
    /// The width week numbers take, separator included.
    pub weeks_len: usize,
    pub first_day: Weekday,
    /// Months per scroll step (`on-scroll`).
    pub shift: i32,
    /// Leaving the module resets the shift (when `on-scroll` is set).
    pub reset_on_leave: bool,
}

impl CalendarConfig {
    pub fn from_config(cal: &Value, locale: Option<&str>) -> Self {
        let s = |k: &str| cal.get(k).and_then(Value::as_str);
        let f = |k: &str| {
            cal.get("format")
                .and_then(|f| f.get(k))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let iso = cal.get("iso8601").and_then(Value::as_bool).unwrap_or(false);
        let first_day = match cal.get("first-day-of-week").and_then(Value::as_i64) {
            Some(d @ 0..=6) => Weekday::try_from(((d + 6) % 7) as u8).unwrap_or(Weekday::Sun),
            Some(d) => {
                tracing::warn!("clock: first-day-of-week = {d} must be in [0, 6]");
                default_first_day(iso, locale)
            }
            None => default_first_day(iso, locale),
        };
        let week_fmt = match s("weeks-numbering") {
            Some("iso") => "{:%V}",
            Some("monday") => "{:%W}",
            Some("sunday") => "{:%U}",
            _ if iso => "{:%V}",
            _ if first_day == Weekday::Mon => "{:%W}",
            _ => "{:%U}",
        };
        let weeks_pos = match s("weeks-pos") {
            Some("left") => WeeksPos::Left,
            Some("right") => WeeksPos::Right,
            _ => WeeksPos::Hidden,
        };
        let (weeks, weeks_len) = match (f("weeks"), weeks_pos) {
            (_, WeeksPos::Hidden) => (week_fmt.to_string(), 0),
            (Some(t), _) => {
                // waybar strips tags and the `{…}` (greedy) to count the template's own text.
                let re = regex::Regex::new(r"</?[^>]+>|\{.*\}").expect("valid regex");
                let extra = re.replace_all(&t, "").chars().count();
                (t.replace("{}", week_fmt), 3 + extra)
            }
            (None, _) => (week_fmt.to_string(), 3),
        };
        let mon_cols = match cal.get("mode-mon-col").and_then(Value::as_i64) {
            Some(c) if c > 0 && 12 % c == 0 => c as u32,
            Some(c) => {
                tracing::warn!("clock: mode-mon-col = {c} must be one of 1, 2, 3, 4, 6, 12");
                3
            }
            None => 1,
        };
        let on_scroll = cal.get("on-scroll").and_then(Value::as_i64);
        CalendarConfig {
            year_mode: s("mode") == Some("year"),
            mon_cols,
            weeks_pos,
            months: f("months").unwrap_or_else(|| "{}".into()),
            weekdays: f("weekdays").unwrap_or_else(|| "{}".into()),
            days: f("days").unwrap_or_else(|| "{}".into()),
            today: f("today").unwrap_or_else(|| "{}".into()),
            weeks,
            weeks_len,
            first_day,
            shift: on_scroll.unwrap_or(1) as i32,
            reset_on_leave: on_scroll.is_some(),
        }
    }
}

/// The locale's first weekday (CLDR territories); Sunday for C, like waybar.
fn default_first_day(iso: bool, locale: Option<&str>) -> Weekday {
    if iso {
        return Weekday::Mon;
    }
    let Some(region) = locale
        .and_then(|l| l.split(['.', '@']).next())
        .and_then(|l| l.split('_').nth(1))
    else {
        return Weekday::Sun;
    };
    const SUNDAY: &[&str] = &[
        "AG", "AS", "BD", "BR", "BS", "BT", "BW", "BZ", "CA", "CN", "CO", "DM", "DO", "ET", "GT",
        "GU", "HK", "HN", "ID", "IL", "IN", "JM", "JP", "KE", "KH", "KR", "LA", "MH", "MM", "MO",
        "MT", "MX", "MZ", "NI", "NP", "PA", "PE", "PH", "PK", "PR", "PT", "PY", "SA", "SG", "SV",
        "TH", "TT", "TW", "UM", "US", "VE", "VI", "WS", "YE", "ZA", "ZW",
    ];
    const SATURDAY: &[&str] = &[
        "AE", "AF", "BH", "DJ", "DZ", "EG", "IQ", "IR", "JO", "KW", "LY", "OM", "QA", "SD", "SY",
    ];
    if SUNDAY.contains(&region) {
        Weekday::Sun
    } else if SATURDAY.contains(&region) {
        Weekday::Sat
    } else {
        Weekday::Mon
    }
}

/// Renders `template` with one string argument (`{}`).
fn with_text(template: &str, text: &str, locale: Option<Locale>) -> String {
    FormatString::new(template).render(&Args::new().positional(text).locale(locale))
}

/// Renders `template` with one time argument (`{:%V}`).
fn with_time(template: &str, m: &Moment, locale: Option<Locale>) -> String {
    FormatString::new(template).render(&Args::new().positional(m.arg()).locale(locale))
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let first = NaiveDate::from_ymd_opt(y, m, 1).expect("valid month");
    let next = first + Months::new(1);
    (next - first).num_days() as u32
}

/// Days from `from` forward to `to` (0..7).
fn wd_diff(to: Weekday, from: Weekday) -> u32 {
    (to.num_days_from_monday() + 7 - from.num_days_from_monday()) % 7
}

/// Lines a month takes: title, weekdays and its weeks.
fn rows_in_month(y: i32, m: u32, first: Weekday) -> u32 {
    let start = NaiveDate::from_ymd_opt(y, m, 1)
        .expect("valid month")
        .weekday();
    2 + (wd_diff(start, first) + days_in_month(y, m)).div_ceil(7)
}

/// The first day of week line `line` (3 and later), when the month has it.
fn week_start(y: i32, m: u32, first: Weekday, line: u32) -> Option<NaiveDate> {
    let idx = line - 2;
    let start = NaiveDate::from_ymd_opt(y, m, 1)?;
    let nth = if start.weekday() == first {
        idx + 1
    } else {
        idx
    };
    let first_occ = 1 + wd_diff(first, start.weekday());
    let day = first_occ + 7 * (nth.checked_sub(1)?);
    (day <= days_in_month(y, m)).then(|| NaiveDate::from_ymd_opt(y, m, day))?
}

/// East Asian wide characters take two columns.
fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFD)
}

fn columns(s: &str) -> usize {
    s.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

fn day_text(d: u32) -> String {
    format!("{d:>2}")
}

/// waybar's `getCalendarLine`.
fn calendar_line(
    today: NaiveDate,
    y: i32,
    m: u32,
    line: u32,
    first: Weekday,
    now: &Moment,
    locale: Option<Locale>,
) -> String {
    let mark = |d: u32| {
        if NaiveDate::from_ymd_opt(y, m, d) == Some(today) {
            "{today}".to_string()
        } else {
            day_text(d)
        }
    };
    let start = NaiveDate::from_ymd_opt(y, m, 1).expect("valid month");
    match line {
        0 => format!(
            "{} {}",
            with_time("{:L%B}", &now.on(start), locale),
            with_time("{:L%Y}", &now.on(start), locale)
        ),
        1 => {
            // A week starting on `first`: 2-column abbreviations.
            let mut day = start + chrono::Days::new(wd_diff(first, start.weekday()) as u64);
            let mut out = vec![];
            for _ in 0..7 {
                let mut name: String = with_time("{:L%a}", &now.on(day), locale);
                while columns(&name) > 2 {
                    name.pop();
                }
                out.push(format!("{}{name}", " ".repeat(2 - columns(&name))));
                day = day.succ_opt().unwrap_or(day);
            }
            out.join(" ")
        }
        2 => {
            let mut wd = start.weekday();
            let mut s = " ".repeat(wd_diff(wd, first) as usize * 3);
            let mut d = 1;
            s += &mark(d);
            wd = wd.succ();
            while wd != first {
                d += 1;
                s += " ";
                s += &mark(d);
                wd = wd.succ();
            }
            s
        }
        _ => {
            let Some(ws) = week_start(y, m, first, line) else {
                return String::new();
            };
            let last = days_in_month(y, m);
            let mut d = ws.day();
            let mut s = mark(d);
            let mut wd = first.succ();
            let mut printed = 1;
            while wd != first && d < last {
                d += 1;
                s += " ";
                s += &mark(d);
                printed += 1;
                wd = wd.succ();
            }
            s + &" ".repeat((7 - printed) * 3)
        }
    }
}

const MONTH_WIDTH: usize = 20;

fn pad(s: &str, width: usize, right: bool) -> String {
    let n = s.chars().count();
    if n >= width {
        return s.to_string();
    }
    let fill = " ".repeat(width - n);
    if right {
        fill + s
    } else {
        s.to_string() + &fill
    }
}

/// waybar's `get_calendar`: `today` marks the current day, `shown` picks the month (or year)
/// to draw. `now` supplies the zone for week numbers and names.
pub fn calendar(
    cfg: &CalendarConfig,
    today: NaiveDate,
    shown: NaiveDate,
    now: &Moment,
    locale: Option<Locale>,
) -> String {
    let first = cfg.first_day;
    let y = shown.year();
    let max_rows = 12 / cfg.mon_cols;
    let pads = " ".repeat(cfg.weeks_len);
    let ml: Vec<u32> = (1..=12)
        .map(|m| {
            if cfg.year_mode || m == shown.month() {
                rows_in_month(y, m, first)
            } else {
                0
            }
        })
        .collect();
    let week_no = |m: u32, line: u32| {
        let date = if line == 2 {
            NaiveDate::from_ymd_opt(y, m, 1)
        } else {
            week_start(y, m, first, line)
        };
        date.map(|d| with_time(&cfg.weeks, &now.on(d), locale))
            .unwrap_or_default()
    };
    let mut tmp = String::new();
    for row in 0..max_rows {
        let cols = row * cfg.mon_cols..(row + 1) * cfg.mon_cols;
        let lines = cols.clone().map(|i| ml[i as usize]).max().unwrap_or(0);
        for line in 0..lines {
            let mut os = String::new();
            for col in 0..cfg.mon_cols {
                let mon = row * cfg.mon_cols + col + 1;
                if !(cfg.year_mode || mon == shown.month()) {
                    continue;
                }
                if col != 0 && cfg.year_mode {
                    os += "   ";
                }
                let has_week = line < ml[mon as usize - 1];
                if cfg.weeks_pos == WeeksPos::Left && line > 1 {
                    if has_week {
                        os += &week_no(mon, line);
                        os += " ";
                    } else {
                        os += &pads;
                    }
                }
                let text = calendar_line(today, y, mon, line, first, now, locale);
                let width = if line < 2 {
                    let wide = text.chars().filter(|c| is_wide(*c)).count();
                    (MONTH_WIDTH + cfg.weeks_len).saturating_sub(wide)
                } else {
                    MONTH_WIDTH
                };
                let right = cfg.weeks_pos == WeeksPos::Left && line != 0;
                os += &pad(&text, width, right);
                if cfg.weeks_pos == WeeksPos::Right && line > 1 {
                    if has_week {
                        os += " ";
                        os += &week_no(mon, line);
                    } else {
                        os += &pads;
                    }
                }
            }
            if line < 2 {
                let template = if line == 0 {
                    &cfg.months
                } else {
                    &cfg.weekdays
                };
                tmp += &with_text(template, &os, locale);
            } else {
                tmp += &os;
            }
            if line + 1 != lines || (row + 1 != max_rows && cfg.year_mode) {
                tmp.push('\n');
            }
        }
        if row + 1 != max_rows && cfg.year_mode {
            tmp.push('\n');
        }
    }
    let today_text = with_text(&cfg.today, &day_text(shown.day()), locale);
    with_text(&cfg.days, &tmp, locale).replace("{today}", &today_text)
}

/// `{ordinal_date}`: `1st`, `12th`, `22nd`.
pub fn ordinal(day: u32) -> String {
    let suffix = match (day % 100, day % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{day}{suffix}")
}

struct Config {
    label: LabelConfig,
    locale: Option<Locale>,
    /// `None` is the local zone.
    zones: Vec<Option<TimeZone>>,
    tooltip_format: Option<String>,
    tz_format: Option<String>,
    calendar: CalendarConfig,
    interval: std::time::Duration,
}

impl From<&Value> for Config {
    fn from(c: &Value) -> Self {
        let zone = |v: &Value| -> Option<Option<TimeZone>> {
            let name = v.as_str()?;
            if name.is_empty() {
                return Some(None);
            }
            match TimeZone::get(name) {
                Ok(tz) => Some(Some(tz)),
                Err(e) => {
                    tracing::warn!("clock: time zone {name:?}: {e}");
                    None
                }
            }
        };
        let mut zones: Vec<Option<TimeZone>> = match c.get("timezones").and_then(Value::as_array) {
            Some(list) if !list.is_empty() => list.iter().filter_map(zone).collect(),
            _ => c.get("timezone").and_then(zone).into_iter().collect(),
        };
        if zones.is_empty() {
            zones.push(None);
        }
        let locale_name = c
            .get("locale")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                ["LC_ALL", "LC_TIME", "LANG"]
                    .iter()
                    .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            });
        let locale = locale_name.as_deref().and_then(locale_from_posix);
        let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);
        Config {
            // The clock renders its own tooltip ({calendar} and friends aren't label args).
            label: LabelConfig::from_config(
                &{
                    let mut c = c.clone();
                    if let Some(o) = c.as_object_mut() {
                        o.remove("tooltip-format");
                    }
                    c
                },
                "{:%H:%M}",
                false,
            ),
            calendar: CalendarConfig::from_config(
                c.get("calendar").unwrap_or(&Value::Null),
                locale_name.as_deref(),
            ),
            locale,
            zones,
            tooltip_format: s("tooltip-format"),
            tz_format: s("timezone-tooltip-format"),
            interval: Ticker::interval_from(c, 60.0),
        }
    }
}

/// What actions and scrolling change.
#[derive(Debug, Default)]
struct State {
    label: LabelState,
    tz: usize,
    year_mode: Option<bool>,
    /// Months the calendar is shifted by.
    shift: i32,
}

impl State {
    fn year_mode(&self, cfg: &Config) -> bool {
        self.year_mode.unwrap_or(cfg.calendar.year_mode)
    }

    /// Runs an internal action; `false` when unknown.
    fn action(&mut self, cfg: &Config, name: &str) -> bool {
        let step = if self.year_mode(cfg) { 12 } else { 1 } * cfg.calendar.shift;
        let n = cfg.zones.len();
        match name {
            "mode" => self.year_mode = Some(!self.year_mode(cfg)),
            "shift_up" => self.shift += step,
            "shift_down" => self.shift -= step,
            "shift_reset" => self.shift = 0,
            "tz_up" if n > 1 => self.tz = (self.tz + 1) % n,
            "tz_down" if n > 1 => self.tz = (self.tz + n - 1) % n,
            "tz_up" | "tz_down" => {}
            _ => match name.split_once(' ') {
                Some(("exec", cmd)) if !cmd.trim().is_empty() => {
                    crate::exec::spawn_detached(cmd.trim(), &[]);
                }
                _ => {
                    tracing::error!("clock: unsupported action {name:?}");
                    return false;
                }
            },
        }
        true
    }
}

fn zone_of(z: &Option<TimeZone>) -> TimeZone {
    z.clone().unwrap_or_else(local_zone)
}

fn render(cfg: &Config, st: &State, ts: Timestamp) -> Content {
    let tz = zone_of(&cfg.zones[st.tz]);
    let now = Moment::new(ts, &tz);
    let args = Args::new().positional(now.arg()).locale(cfg.locale);
    let tooltip = cfg
        .tooltip_format
        .as_deref()
        .map(|t| tooltip(cfg, st, &now, ts, t));
    let mut content = st.label.render(
        &cfg.label,
        Render {
            args,
            ..Default::default()
        },
    );
    // waybar's tooltip is the rendered tooltip-format or nothing.
    content.tooltip = match (cfg.label.tooltip, tooltip) {
        (true, Some(t)) if !t.is_empty() => Some(crate::runtime::TooltipContent {
            text: t,
            markup: true,
        }),
        _ => None,
    };
    content
}

fn tooltip(cfg: &Config, st: &State, now: &Moment, ts: Timestamp, template: &str) -> String {
    let today = now.at.date_naive();
    let shown = if st.shift >= 0 {
        today.checked_add_months(Months::new(st.shift as u32))
    } else {
        today.checked_sub_months(Months::new(st.shift.unsigned_abs()))
    }
    .unwrap_or(today);
    let mut text = template.to_string();
    if text.contains("{tz_list}") {
        text = text.replace("{tz_list}", &tz_list(cfg, st, ts));
    }
    if text.contains("{calendar}") {
        let cal_cfg = CalendarConfig {
            year_mode: st.year_mode(cfg),
            ..cfg.calendar.clone()
        };
        let shifted = now.on(shown);
        let cal = calendar(&cal_cfg, today, shown, &shifted, cfg.locale);
        let cal = match FormatString::parse(&cal) {
            Ok(f) => f.render(&Args::new().positional(shifted.arg()).locale(cfg.locale)),
            Err(_) => cal,
        };
        text = text.replace("{calendar}", &cal);
    }
    if text.contains("{ordinal_date}") {
        text = text.replace("{ordinal_date}", &ordinal(shown.day()));
    }
    let text = with_time(&text, now, cfg.locale);
    // Pango has no classes: waybar swaps `class='today'` for a color read from CSS
    // (`.calendar-today`). noren drops the attribute (see docs/known-limits.md).
    strip_calendar_classes(&text)
}

fn strip_calendar_classes(s: &str) -> String {
    let mut out = s.to_string();
    for c in ["today", "days", "weeks", "weekdays", "months"] {
        out = out
            .replace(&format!(" class='{c}'"), "")
            .replace(&format!("class='{c}'"), "");
    }
    out
}

/// `{tz_list}`: the other zones (never the local one), each in `timezone-tooltip-format` or
/// the label format.
fn tz_list(cfg: &Config, st: &State, ts: Timestamp) -> String {
    if cfg.zones.len() == 1 {
        return String::new();
    }
    let format = match &cfg.tz_format {
        Some(f) => FormatString::new(f),
        None => cfg.label.format(None, None, st.label.alt).clone(),
    };
    cfg.zones
        .iter()
        .enumerate()
        .filter(|(i, z)| z.is_some() && (*i != st.tz || cfg.tz_format.is_some()))
        .map(|(_, z)| {
            let m = Moment::new(ts, &zone_of(z));
            format.render(&Args::new().positional(m.arg()).locale(cfg.locale))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Clock(Config);

impl Module for Clock {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let cfg = self.0;
            let mut st = State::default();
            let mut ticker = Ticker::new(cfg.interval, true);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    cmd = ctx.commands.recv() => {
                        match cmd {
                            None => return,
                            Some(Command::Event { name, .. }) => {
                                if name == "pointer-leave" {
                                    if !cfg.calendar.reset_on_leave || st.shift == 0 {
                                        continue;
                                    }
                                    st.shift = 0;
                                } else if !st.label.handle_event(&cfg.label, &name) {
                                    continue;
                                }
                            }
                            Some(Command::Action(a)) => {
                                st.action(&cfg, &a);
                            }
                            Some(Command::Refresh) => ticker.reset(),
                            Some(_) => continue,
                        }
                    }
                }
                ctx.publish(render(&cfg, &st, Timestamp::now()));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(date: &str) -> (NaiveDate, Moment) {
        let d: NaiveDate = date.parse().unwrap();
        let tz = TimeZone::get("Europe/Paris").unwrap();
        let ts: Timestamp = format!("{date}T10:30:00Z").parse().unwrap();
        (d, Moment::new(ts, &tz))
    }

    fn cal(cfg: Value, date: &str) -> String {
        let (d, m) = at(date);
        calendar(&CalendarConfig::from_config(&cfg, None), d, d, &m, None)
    }

    // Golden outputs, derived by hand from waybar's get_calendar (C locale, Sunday first).
    #[test]
    fn month_golden() {
        let want = [
            "December 2026       ",
            "Su Mo Tu We Th Fr Sa",
            "       1  2  3  4  5",
            " 6  7  8  9 [10] 11 12",
            "13 14 15 16 17 18 19",
            "20 21 22 23 24 25 26",
            "27 28 29 30 31      ",
        ]
        .join("\n");
        let got = cal(json!({"format": {"today": "[{}]"}}), "2026-12-10");
        assert_eq!(got, want);
        // Without a today template the day stays as is.
        assert!(cal(json!({}), "2026-12-10").contains(" 9 10 11"));
    }

    #[test]
    fn monday_first_with_weeks() {
        let want = "\
<b>February 2027          </b>
   Mo Tu We Th Fr Sa Su
05  1  2  3  4  5  6  7
06  8  9 10 11 12 13 14
07 15 16 17 18 19 20 21
08 22 23 24 25 26 27 28";
        let got = cal(
            json!({"first-day-of-week": 1, "weeks-pos": "left", "weeks-numbering": "iso",
                   "format": {"months": "<b>{}</b>"}}),
            "2027-02-15",
        );
        assert_eq!(got, want);
        let right = cal(
            json!({"first-day-of-week": 1, "weeks-pos": "right",
                   "format": {"weeks": "W{}"}}),
            "2027-02-15",
        );
        let lines: Vec<&str> = right.lines().collect();
        assert_eq!(lines[0], "February 2027           ");
        assert_eq!(lines[1], "Mo Tu We Th Fr Sa Su    ");
        assert_eq!(lines[2], " 1  2  3  4  5  6  7 W05");
    }

    #[test]
    fn year_mode_layout() {
        let got = cal(json!({"mode": "year", "mode-mon-col": 3}), "2026-12-10");
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(
            lines[0],
            "January 2026           February 2026          March 2026          "
        );
        assert_eq!(
            lines[2],
            "             1  2  3    1  2  3  4  5  6  7    1  2  3  4  5  6  7"
        );
        // Four rows of three months, separated by a blank line.
        assert_eq!(got.split("\n\n").count(), 4);
        assert!(!got.contains("{today}") && got.contains("10"));
    }

    #[test]
    fn helpers() {
        assert_eq!(rows_in_month(2026, 12, Weekday::Sun), 7);
        assert_eq!(rows_in_month(2027, 2, Weekday::Mon), 6);
        assert_eq!(rows_in_month(2026, 8, Weekday::Sun), 8);
        assert_eq!(ordinal(1), "1st");
        assert_eq!(ordinal(12), "12th");
        assert_eq!(ordinal(22), "22nd");
        assert_eq!(ordinal(23), "23rd");
        assert_eq!(default_first_day(false, Some("fr_FR.UTF-8")), Weekday::Mon);
        assert_eq!(default_first_day(false, Some("en_US.UTF-8")), Weekday::Sun);
        assert_eq!(default_first_day(false, None), Weekday::Sun);
        assert_eq!(default_first_day(true, Some("en_US")), Weekday::Mon);
    }

    #[test]
    fn label_zones_and_actions() {
        let cfg = Config::from(&json!({
            "format": "{:%H:%M %Z}",
            "timezones": ["Europe/Paris", "America/New_York", ""],
            "tooltip-format": "{tz_list}",
            "timezone-tooltip-format": "{:%H:%M %Z}",
            "actions": {"on-scroll-up": "tz_up"}
        }));
        let ts: Timestamp = "2026-12-10T10:30:00Z".parse().unwrap();
        let mut st = State::default();
        let c = render(&cfg, &st, ts);
        assert_eq!(c.text, "11:30 CET");
        assert_eq!(c.tooltip.unwrap().text, "11:30 CET\n05:30 EST");
        assert!(st.action(&cfg, "tz_up"));
        assert_eq!(render(&cfg, &st, ts).text, "05:30 EST");
        st.action(&cfg, "tz_down");
        st.action(&cfg, "tz_down");
        assert_eq!(st.tz, 2, "wraps to the local zone");
        assert!(!st.action(&cfg, "bogus"));
    }

    #[test]
    fn calendar_tooltip_shifts() {
        let cfg = Config::from(&json!({
            "timezone": "Europe/Paris",
            "tooltip-format": "<tt>{calendar}</tt> {ordinal_date}",
            "calendar": {"on-scroll": 1, "format": {"today": "<b>{}</b>"}}
        }));
        let ts: Timestamp = "2026-12-10T10:30:00Z".parse().unwrap();
        let mut st = State::default();
        let t = render(&cfg, &st, ts).tooltip.unwrap().text;
        assert!(t.starts_with("<tt>December 2026"));
        assert!(t.contains(" 9 <b>10</b> 11"));
        assert!(t.ends_with("</tt> 10th"));
        st.action(&cfg, "shift_up");
        let t = render(&cfg, &st, ts).tooltip.unwrap().text;
        assert!(t.starts_with("<tt>January 2027"));
        assert!(!t.contains("<b>"), "today isn't in January");
        st.action(&cfg, "mode");
        st.action(&cfg, "shift_down");
        assert_eq!(st.shift, -11);
        st.action(&cfg, "shift_reset");
        assert_eq!(st.shift, 0);
        // No tooltip-format, no tooltip.
        let plain = Config::from(&json!({}));
        assert!(render(&plain, &State::default(), ts).tooltip.is_none());
    }

    // NORE-461: 12-hour time, localized names, right-to-left scripts, first weekdays.
    #[test]
    fn twelve_hour_and_locales() {
        let ts: Timestamp = "2026-12-10T13:05:00Z".parse().unwrap();
        let show = |c: Value| render(&Config::from(&c), &State::default(), ts).text;
        assert_eq!(
            show(
                json!({"format": "{:%I:%M %p}", "timezone": "Europe/Paris", "locale": "en_US.UTF-8"})
            ),
            "02:05 PM"
        );
        assert_eq!(
            show(
                json!({"format": "{:L%A %e %B}", "timezone": "Europe/Paris", "locale": "de_DE.UTF-8"})
            ),
            "Donnerstag 10 Dezember"
        );
        // Arabic and Hebrew render their own scripts (CoreText lays them out right to left).
        let ar =
            show(json!({"format": "{:L%A}", "timezone": "Europe/Paris", "locale": "ar_EG.UTF-8"}));
        assert!(
            ar.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)),
            "{ar}"
        );
        let he = show(
            json!({"format": "{:L%B}", "timezone": "Asia/Jerusalem", "locale": "he_IL.UTF-8"}),
        );
        assert!(
            he.chars().any(|c| ('\u{0590}'..='\u{05FF}').contains(&c)),
            "{he}"
        );
    }

    #[test]
    fn first_weekday_by_region() {
        assert_eq!(default_first_day(false, Some("en_US.UTF-8")), Weekday::Sun);
        assert_eq!(default_first_day(false, Some("de_DE.UTF-8")), Weekday::Mon);
        assert_eq!(default_first_day(false, Some("ar_EG.UTF-8")), Weekday::Sat);
        assert_eq!(default_first_day(false, Some("he_IL")), Weekday::Sun);
        assert_eq!(
            default_first_day(false, None),
            Weekday::Sun,
            "C locale, as waybar"
        );
        assert_eq!(
            default_first_day(true, Some("en_US")),
            Weekday::Mon,
            "iso weeks"
        );
        // An Arabic calendar: Saturday first, aligned columns.
        let (d, m) = at("2026-12-10");
        let cfg = CalendarConfig::from_config(&json!({}), Some("ar_EG.UTF-8"));
        let got = calendar(&cfg, d, d, &m, locale_from_posix("ar_EG.UTF-8"));
        let rows: Vec<&str> = got
            .lines()
            .skip(2)
            .filter(|l| !l.trim().is_empty())
            .collect();
        assert!(rows.len() >= 5, "{got}");
        let width = |l: &str| columns(l);
        assert!(
            rows.windows(2)
                .all(|w| width(w[0]) == width(w[1]) || w[1] == *rows.last().unwrap()),
            "{got}"
        );
    }

    #[test]
    fn localized_names() {
        let (d, m) = at("2026-12-10");
        let cfg = CalendarConfig::from_config(&json!({}), Some("fr_FR.UTF-8"));
        let got = calendar(&cfg, d, d, &m, locale_from_posix("fr_FR.UTF-8"));
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines[0].trim_end(), "décembre 2026");
        assert_eq!(lines[1], "lu ma me je ve sa di");
    }
}
