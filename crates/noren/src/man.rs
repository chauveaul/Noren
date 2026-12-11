//! `noren man <dir>` (hidden, NORE-510/508): man pages and the markdown CLI reference, both
//! from clap's command tree, so they can't drift from `--help`. Writes `noren.1`,
//! `noren-<subcommand>.1` for subcommands with their own options or subcommands, and
//! `cli.md`. `noren.5` (the config file) comes from scripts/gen-docs.py.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use clap::{Arg, Command, CommandFactory};

use crate::cli::Cli;

pub fn write(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let root = Cli::command();
    std::fs::write(dir.join("noren.1"), roff_page(&root, "noren", true))?;
    for sub in root.get_subcommands().filter(|s| !s.is_hide_set()) {
        if has_page(sub) {
            let name = format!("noren-{}", sub.get_name());
            std::fs::write(dir.join(format!("{name}.1")), roff_page(sub, &name, false))?;
        }
    }
    std::fs::write(dir.join("cli.md"), markdown(&root))?;
    Ok(())
}

/// Subcommands worth their own page: ones with options or subcommands of their own.
fn has_page(c: &Command) -> bool {
    c.get_subcommands().any(|s| !s.is_hide_set())
        || c.get_arguments()
            .any(|a| !a.is_global_set() && !is_builtin(a))
}

fn is_builtin(a: &Arg) -> bool {
    matches!(a.get_id().as_str(), "help" | "version")
}

fn roff_escape(s: &str) -> String {
    let s = s.replace('\\', "\\e").replace('-', "\\-");
    // A leading dot or quote would start a request.
    s.lines()
        .map(|l| {
            if l.starts_with('.') || l.starts_with('\'') {
                format!("\\&{l}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The command's description as a sentence (clap's are often written without the period).
fn about(c: &Command) -> String {
    let a = c
        .get_long_about()
        .or(c.get_about())
        .map(ToString::to_string)
        .unwrap_or_default();
    let a = a.trim().to_string();
    if a.is_empty() || a.ends_with(['.', ')', ':']) {
        a
    } else {
        format!("{a}.")
    }
}

/// Whether the option takes a value (not a switch).
fn takes_value(a: &Arg) -> bool {
    matches!(
        a.get_action(),
        clap::ArgAction::Set | clap::ArgAction::Append
    )
}

fn arg_spec(a: &Arg) -> String {
    let values = if !a.is_positional() && !takes_value(a) {
        String::new()
    } else {
        value_names(a)
    };
    spec_with(a, values)
}

fn value_names(a: &Arg) -> String {
    a.get_value_names()
        .map(|v| {
            v.iter()
                .map(|n| format!("<{n}>"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| {
            if takes_value(a) {
                format!("<{}>", a.get_id().as_str().to_uppercase())
            } else {
                String::new()
            }
        })
}

fn spec_with(a: &Arg, values: String) -> String {
    if a.is_positional() {
        return values;
    }
    let mut names = vec![];
    if let Some(s) = a.get_short() {
        names.push(format!("-{s}"));
    }
    if let Some(l) = a.get_long() {
        names.push(format!("--{l}"));
    }
    let names = names.join(", ");
    if values.is_empty() {
        names
    } else {
        format!("{names} {values}")
    }
}

fn arg_help(a: &Arg) -> String {
    let mut h = a
        .get_long_help()
        .or(a.get_help())
        .map(ToString::to_string)
        .unwrap_or_default();
    let possible: Vec<String> = a
        .get_possible_values()
        .iter()
        .filter(|p| !p.is_hide_set())
        .map(|p| p.get_name().to_string())
        .collect();
    if !possible.is_empty() && takes_value(a) {
        let _ = write!(h, " [possible values: {}]", possible.join(", "));
    }
    h
}

fn visible_args(c: &Command) -> impl Iterator<Item = &Arg> {
    c.get_arguments().filter(|a| !a.is_hide_set())
}

fn roff_page(c: &Command, name: &str, top: bool) -> String {
    let mut out = String::new();
    let version = env!("CARGO_PKG_VERSION");
    let _ = writeln!(
        out,
        ".TH {} 1 \"\" \"noren {version}\" \"noren manual\"",
        name.to_uppercase()
    );
    let _ = writeln!(
        out,
        ".SH NAME\n{} \\- {}",
        roff_escape(name),
        roff_escape(
            c.get_about()
                .map(ToString::to_string)
                .unwrap_or_default()
                .as_str()
        )
    );
    let usage = if top {
        "noren [OPTIONS] [COMMAND]".to_string()
    } else {
        let mut u = format!("noren {}", c.get_name());
        if visible_args(c).any(|a| !a.is_positional() && !is_builtin(a)) {
            u.push_str(" [OPTIONS]");
        }
        for a in visible_args(c).filter(|a| a.is_positional()) {
            u.push(' ');
            u.push_str(&arg_spec(a));
        }
        if c.get_subcommands().any(|s| !s.is_hide_set()) {
            u.push_str(" <COMMAND>");
        }
        u
    };
    let _ = writeln!(out, ".SH SYNOPSIS\n.B {}", roff_escape(&usage));
    let _ = writeln!(out, ".SH DESCRIPTION\n{}", roff_escape(&about(c)));
    if top {
        let _ = writeln!(
            out,
            "With no command, noren starts the bar: one per display (and per `output` rule) from \
             the config, styled by the style sheet, both reloaded when they change. The flags \
             mirror waybar's."
        );
    }
    let opts: Vec<&Arg> = visible_args(c)
        .filter(|a| !is_builtin(a) && (top || !a.is_global_set()))
        .collect();
    if !opts.is_empty() {
        out.push_str(".SH OPTIONS\n");
        for a in opts {
            let _ = writeln!(
                out,
                ".TP\n\\fB{}\\fR\n{}",
                roff_escape(&arg_spec(a)),
                roff_escape(&arg_help(a))
            );
        }
    }
    let subs: Vec<&Command> = c.get_subcommands().filter(|s| !s.is_hide_set()).collect();
    if !subs.is_empty() {
        out.push_str(".SH COMMANDS\n");
        for s in subs {
            let page = if top && has_page(s) {
                format!(" See \\fBnoren\\-{}\\fR(1).", roff_escape(s.get_name()))
            } else {
                String::new()
            };
            let args: Vec<String> = visible_args(s)
                .filter(|a| a.is_positional())
                .map(arg_spec)
                .collect();
            let _ = writeln!(
                out,
                ".TP\n\\fB{}\\fR{}\n{}{page}",
                roff_escape(s.get_name()),
                if args.is_empty() {
                    String::new()
                } else {
                    format!(" {}", roff_escape(&args.join(" ")))
                },
                roff_escape(&about(s))
            );
        }
    }
    if top {
        out.push_str(
            ".SH FILES\n\
             .TP\n~/.config/noren/config.jsonc, ~/.config/noren/style.css\n\
             The config and style sheet (`config` and `config.json` work too). Without them, \
             noren reads ~/.config/waybar/. See \\fBnoren\\fR(5).\n\
             .TP\n~/Library/Logs/noren/\nLogs and crash reports.\n\
             .SH ENVIRONMENT\n\
             .TP\nNOREN_SOCKET\nThe control socket (`noren msg`).\n\
             .TP\nNOREN_LOG, RUST_LOG\nLog filter, e.g. `debug` or `noren=debug`.\n\
             .TP\nNOREN_LANG\nLanguage of noren's own messages (en, fr).\n\
             .TP\nNOREN_DEBUG=layout\nOutline every box at start.\n\
             .SH SEE ALSO\n\\fBnoren\\fR(5), \\fBwaybar\\fR(5), https://chauveaul.github.io/Noren/\n",
        );
    } else {
        out.push_str(".SH SEE ALSO\n\\fBnoren\\fR(1), \\fBnoren\\fR(5)\n");
    }
    out
}

/// Markdown table text: pipes escaped, one line, `<word>` outside code spans kept as text.
fn md_cell(s: &str) -> String {
    s.replace('|', "\\|")
        .replace('\n', " ")
        .split('`')
        .enumerate()
        .map(|(i, part)| {
            if i % 2 == 0 {
                part.replace('<', "&lt;").replace('>', "&gt;")
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("`")
}

fn markdown(root: &Command) -> String {
    let mut out = String::from(
        "# Command line\n\n\
         <!-- Generated by `noren man` from the CLI definition; don't edit. -->\n\n\
         With no command, `noren` starts the bar. Its flags mirror waybar's, so launch scripts \
         keep working.\n\n```text\nnoren [OPTIONS] [COMMAND]\n```\n\n",
    );
    let table = |out: &mut String, c: &Command, include_global: bool| {
        let args: Vec<&Arg> = visible_args(c)
            .filter(|a| !is_builtin(a) && (include_global || !a.is_global_set()))
            .collect();
        if args.is_empty() {
            return;
        }
        out.push_str("| Option | Meaning |\n|---|---|\n");
        for a in args {
            let _ = writeln!(out, "| `{}` | {} |", arg_spec(a), md_cell(&arg_help(a)));
        }
        out.push('\n');
    };
    table(&mut out, root, true);
    out.push_str("## Commands\n\n");
    for s in root.get_subcommands().filter(|s| !s.is_hide_set()) {
        let args: Vec<String> = visible_args(s)
            .filter(|a| a.is_positional())
            .map(arg_spec)
            .collect();
        let _ = writeln!(
            out,
            "### `noren {}{}`\n\n{}\n",
            s.get_name(),
            if args.is_empty() {
                String::new()
            } else {
                format!(" {}", args.join(" "))
            },
            about(s)
        );
        table(&mut out, s, false);
        let subs: Vec<&Command> = s.get_subcommands().filter(|x| !x.is_hide_set()).collect();
        if !subs.is_empty() {
            out.push_str("| Command | Meaning |\n|---|---|\n");
            for x in subs {
                let args: Vec<String> = visible_args(x)
                    .filter(|a| !is_builtin(a) && !a.is_global_set())
                    .map(arg_spec)
                    .collect();
                let _ = writeln!(
                    out,
                    "| `{}{}` | {} |",
                    x.get_name(),
                    if args.is_empty() {
                        String::new()
                    } else {
                        format!(" {}", args.join(" "))
                    },
                    md_cell(&about(x))
                );
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_cover_every_visible_command() {
        let root = Cli::command();
        let page = roff_page(&root, "noren", true);
        assert!(page.starts_with(".TH NOREN 1"));
        let md = markdown(&root);
        for s in root.get_subcommands().filter(|s| !s.is_hide_set()) {
            assert!(
                page.contains(&roff_escape(s.get_name())),
                "{}",
                s.get_name()
            );
            assert!(
                md.contains(&format!("### `noren {}", s.get_name())),
                "{}",
                s.get_name()
            );
        }
        assert!(md.contains("`-c, --config <FILE>`"));
    }

    #[test]
    fn roff_escapes_requests_and_dashes() {
        assert_eq!(roff_escape(".x -y"), "\\&.x \\-y");
    }
}
