//! waybar's regex rewriting (`util/rewrite_string.cpp`, `util/regex_collection.cpp`).
//!
//! Both are case-insensitive and take rules from a JSON object. Like jsoncpp, serde_json keeps
//! object keys sorted, so rules apply in key order. Replacements use `$1`, `${name}`
//! (ECMAScript's `$&` isn't supported).

use regex::{Regex, RegexBuilder};
use serde_json::Value;

/// Compiled `{regex: replacement}` rules.
#[derive(Debug, Clone, Default)]
pub struct Rules(Vec<(Regex, String)>);

impl Rules {
    /// Rules from a config object; invalid regexes are logged and skipped.
    pub fn from_config(v: Option<&Value>) -> Self {
        let Some(map) = v.and_then(Value::as_object) else {
            return Rules(vec![]);
        };
        Rules(
            map.iter()
                .filter_map(|(k, r)| {
                    let r = r.as_str()?;
                    match RegexBuilder::new(k).case_insensitive(true).build() {
                        Ok(re) => Some((re, r.to_string())),
                        Err(e) => {
                            tracing::warn!("invalid rewrite rule {k:?}: {e}");
                            None
                        }
                    }
                })
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `rewrite`: every rule whose regex matches the *whole* value replaces it, in turn.
    pub fn rewrite(&self, value: &str) -> String {
        let mut res = value.to_string();
        for (re, repl) in &self.0 {
            if let Some(c) = re.captures(&res) {
                let whole = c
                    .get(0)
                    .is_some_and(|m| m.start() == 0 && m.end() == res.len());
                if whole {
                    let mut out = String::new();
                    c.expand(repl, &mut out);
                    res = out;
                }
            }
        }
        res
    }

    /// `window-rewrite`: the first rule that matches anywhere in `value`, expanded; `None`
    /// when no rule matches.
    pub fn find(&self, value: &str) -> Option<String> {
        self.0.iter().find_map(|(re, repl)| {
            let c = re.captures(value)?;
            let mut out = String::new();
            c.expand(repl, &mut out);
            Some(out)
        })
    }
}

/// waybar's `{app_id}` / `{title}` substitution in rewrite results.
pub fn substitute(template: &str, app_id: &str, title: &str) -> String {
    template
        .replace("{app_id}", app_id)
        .replace("{title}", title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rewrite_matches_whole_values() {
        let r = Rules::from_config(Some(&json!({
            "(.*) — Zen Browser": "$1",
            "^$": "—",
            "kitty": "term"
        })));
        assert_eq!(r.rewrite("noren docs — ZEN browser"), "noren docs");
        assert_eq!(r.rewrite(""), "—");
        // A partial match doesn't rewrite.
        assert_eq!(r.rewrite("kitty window"), "kitty window");
        assert_eq!(r.rewrite("Kitty"), "term");
        assert_eq!(
            Rules::from_config(Some(&json!({"(": "x"}))).rewrite("("),
            "("
        );
    }

    #[test]
    fn find_takes_the_first_match() {
        let r = Rules::from_config(Some(&json!({
            "app_id<com\\.apple\\.Safari>": "S",
            "title<.*youtube.*>": "Y",
            "app_id<(.*)>": "[$1]"
        })));
        // Keys are sorted: `app_id<(.*)>` comes before `app_id<com…>`.
        assert_eq!(
            r.find("app_id<com.apple.Safari>").as_deref(),
            Some("[com.apple.Safari]")
        );
        assert_eq!(r.find("title<My YouTube video>").as_deref(), Some("Y"));
        assert_eq!(r.find("nothing"), None);
        assert_eq!(substitute("{app_id}: {title}", "a", "t"), "a: t");
    }
}
