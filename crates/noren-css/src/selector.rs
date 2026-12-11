//! Selectors: the subset GTK 3 supports, parsed with cssparser's tokenizer and matched
//! right-to-left against a [`StyleTree`].
//!
//! We don't use Servo's `selectors` crate: its API is tied to Stylo internals and changes with
//! every release, while GTK's selector language is small (see ADR-002, amendment 1).

use cssparser::{Parser, Token};

use crate::error::{custom, PResult};
use crate::tree::{state, NodeId, StyleTree};

#[derive(Clone, Debug, PartialEq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pseudo {
    State(u8),
    FirstChild,
    LastChild,
    OnlyChild,
    /// `an+b`, 1-based like CSS.
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    Not(Vec<Compound>),
    /// Never matches (`:backdrop` is treated as "window inactive", which a bar never is).
    Never,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compound {
    /// Element name; `None` = `*` or omitted.
    pub name: Option<String>,
    pub ids: Vec<String>,
    pub classes: Vec<String>,
    pub pseudos: Vec<Pseudo>,
}

/// A complex selector, stored right to left: `parts[0]` is the subject; each later part is
/// reached from the previous one through its combinator.
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    pub parts: Vec<(Compound, Combinator)>,
    pub specificity: u32,
}

impl Selector {
    /// The subject compound's most selective key, for rule bucketing.
    pub fn key(&self) -> RuleKey<'_> {
        let subject = &self.parts[0].0;
        if let Some(id) = subject.ids.first() {
            RuleKey::Id(id)
        } else if let Some(c) = subject.classes.first() {
            RuleKey::Class(c)
        } else if let Some(n) = &subject.name {
            RuleKey::Name(n)
        } else {
            RuleKey::Universal
        }
    }

    pub fn has_sibling_combinator(&self) -> bool {
        self.parts
            .iter()
            .any(|(_, c)| matches!(c, Combinator::NextSibling | Combinator::LaterSibling))
    }

    pub fn matches(&self, tree: &StyleTree, node: NodeId) -> bool {
        matches_from(&self.parts, 0, tree, node, false)
    }

    /// Whether the selector would match `node` in some pointer state: `:hover`, `:active`,
    /// `:focus`, `:checked` and `:disabled` count as true (selector coverage, NORE-425).
    pub fn matches_in_any_state(&self, tree: &StyleTree, node: NodeId) -> bool {
        matches_from(&self.parts, 0, tree, node, true)
    }
}

impl std::fmt::Display for Selector {
    /// The selector as CSS, normalized (`#a  >  b:hover` → `#a > b:hover`).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (compound, _)) in self.parts.iter().enumerate().rev() {
            write!(f, "{compound}")?;
            if i > 0 {
                let sep = match self.parts[i - 1].1 {
                    Combinator::Descendant => " ",
                    Combinator::Child => " > ",
                    Combinator::NextSibling => " + ",
                    Combinator::LaterSibling => " ~ ",
                };
                f.write_str(sep)?;
            }
        }
        Ok(())
    }
}

impl std::fmt::Display for Compound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let empty = self.ids.is_empty() && self.classes.is_empty() && self.pseudos.is_empty();
        match &self.name {
            Some(n) => f.write_str(n)?,
            None if empty => f.write_str("*")?,
            None => {}
        }
        for id in &self.ids {
            write!(f, "#{id}")?;
        }
        for c in &self.classes {
            write!(f, ".{c}")?;
        }
        for p in &self.pseudos {
            match p {
                Pseudo::State(bit) => f.write_str(match *bit {
                    state::HOVER => ":hover",
                    state::ACTIVE => ":active",
                    state::FOCUS => ":focus",
                    state::CHECKED => ":checked",
                    state::DISABLED => ":disabled",
                    _ => ":state",
                })?,
                Pseudo::FirstChild => f.write_str(":first-child")?,
                Pseudo::LastChild => f.write_str(":last-child")?,
                Pseudo::OnlyChild => f.write_str(":only-child")?,
                Pseudo::NthChild(a, b) => write!(f, ":nth-child({a}n+{b})")?,
                Pseudo::NthLastChild(a, b) => write!(f, ":nth-last-child({a}n+{b})")?,
                Pseudo::Not(list) => {
                    let inner: Vec<String> = list.iter().map(ToString::to_string).collect();
                    write!(f, ":not({})", inner.join(", "))?
                }
                Pseudo::Never => f.write_str(":backdrop")?,
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleKey<'a> {
    Id(&'a str),
    Class(&'a str),
    Name(&'a str),
    Universal,
}

fn matches_from(
    parts: &[(Compound, Combinator)],
    i: usize,
    tree: &StyleTree,
    node: NodeId,
    any_state: bool,
) -> bool {
    let (compound, _) = &parts[i];
    if !compound.matches_with(tree, node, any_state) {
        return false;
    }
    let Some((_, combinator)) = parts.get(i + 1).map(|_| &parts[i]) else {
        return true;
    };
    match combinator {
        Combinator::Child => tree
            .parent(node)
            .is_some_and(|p| matches_from(parts, i + 1, tree, p, any_state)),
        Combinator::Descendant => {
            let mut cur = tree.parent(node);
            while let Some(p) = cur {
                if matches_from(parts, i + 1, tree, p, any_state) {
                    return true;
                }
                cur = tree.parent(p);
            }
            false
        }
        Combinator::NextSibling => tree
            .prev_sibling(node)
            .is_some_and(|s| matches_from(parts, i + 1, tree, s, any_state)),
        Combinator::LaterSibling => {
            let mut cur = tree.prev_sibling(node);
            while let Some(s) = cur {
                if matches_from(parts, i + 1, tree, s, any_state) {
                    return true;
                }
                cur = tree.prev_sibling(s);
            }
            false
        }
    }
}

impl Compound {
    pub fn matches(&self, tree: &StyleTree, node: NodeId) -> bool {
        self.matches_with(tree, node, false)
    }

    fn matches_with(&self, tree: &StyleTree, node: NodeId, any_state: bool) -> bool {
        let n = tree.node(node);
        if let Some(name) = &self.name {
            if &n.name != name {
                return false;
            }
        }
        if !self.ids.iter().all(|id| n.id.as_deref() == Some(id)) {
            return false;
        }
        if !self
            .classes
            .iter()
            .all(|c| n.classes.iter().any(|nc| nc == c))
        {
            return false;
        }
        self.pseudos.iter().all(|p| match p {
            Pseudo::State(bit) => any_state || n.state & bit != 0,
            Pseudo::FirstChild => tree.index_in_parent(node).0 == 0,
            Pseudo::LastChild => {
                let (i, len) = tree.index_in_parent(node);
                i + 1 == len
            }
            Pseudo::OnlyChild => tree.index_in_parent(node).1 == 1,
            Pseudo::NthChild(a, b) => nth(*a, *b, tree.index_in_parent(node).0 as i32 + 1),
            Pseudo::NthLastChild(a, b) => {
                let (i, len) = tree.index_in_parent(node);
                nth(*a, *b, (len - i) as i32)
            }
            Pseudo::Not(list) => !list.iter().any(|c| c.matches(tree, node)),
            Pseudo::Never => false,
        })
    }

    fn specificity(&self) -> u32 {
        let mut a = self.ids.len() as u32;
        let mut b = self.classes.len() as u32;
        let mut c = self.name.is_some() as u32;
        for p in &self.pseudos {
            match p {
                // :not() counts its argument (CSS 3).
                Pseudo::Not(list) => {
                    let s = list.iter().map(Compound::specificity).max().unwrap_or(0);
                    a += s >> 20;
                    b += (s >> 10) & 0x3ff;
                    c += s & 0x3ff;
                }
                _ => b += 1,
            }
        }
        (a.min(0x3ff) << 20) | (b.min(0x3ff) << 10) | c.min(0x3ff)
    }
}

/// Does 1-based position `pos` match `an+b`?
fn nth(a: i32, b: i32, pos: i32) -> bool {
    if a == 0 {
        pos == b
    } else {
        let n = pos - b;
        n % a == 0 && n / a >= 0
    }
}

/// Parse a comma-separated selector list. One invalid selector invalidates the whole list,
/// as in CSS and GTK.
pub fn parse_selector_list<'i>(input: &mut Parser<'i>) -> PResult<Vec<Selector>> {
    input.parse_comma_separated(parse_selector)
}

fn parse_selector<'i>(input: &mut Parser<'i>) -> PResult<Selector> {
    let location = input.current_source_location();
    let mut parts_ltr: Vec<(Compound, Option<Combinator>)> = Vec::new();
    let mut pending: Option<Combinator> = None;
    input.skip_whitespace();
    loop {
        let (compound, consumed) = parse_compound(input)?;
        if !consumed {
            if parts_ltr.is_empty() || pending.is_some() {
                return Err(match input.next() {
                    Ok(t) => custom(location, format!("unsupported selector syntax near {t:?}")),
                    Err(_) => custom(location, "empty selector"),
                });
            }
            break;
        }
        parts_ltr.push((compound, pending.take()));
        // Combinator: whitespace alone means descendant.
        let mut saw_ws = false;
        loop {
            let state = input.state();
            match input.next_including_whitespace() {
                Ok(Token::WhiteSpace(_)) => saw_ws = true,
                Ok(Token::Delim('>')) => pending = Some(Combinator::Child),
                Ok(Token::Delim('+')) => pending = Some(Combinator::NextSibling),
                Ok(Token::Delim('~')) => pending = Some(Combinator::LaterSibling),
                Ok(_) => {
                    input.reset(&state);
                    break;
                }
                Err(_) => {
                    input.reset(&state);
                    break;
                }
            }
        }
        if input.is_exhausted() {
            if pending.is_some() {
                return Err(custom(location, "selector ends with a combinator"));
            }
            break;
        }
        if pending.is_none() {
            if saw_ws {
                pending = Some(Combinator::Descendant);
            } else {
                return Err(match input.next() {
                    Ok(t) => custom(location, format!("unsupported selector syntax near {t:?}")),
                    Err(_) => custom(location, "invalid selector"),
                });
            }
        }
    }
    // Convert to right-to-left with the combinator linking each part to its left neighbor.
    let mut parts = Vec::with_capacity(parts_ltr.len());
    for i in (0..parts_ltr.len()).rev() {
        let combinator = if i == 0 {
            Combinator::Descendant
        } else {
            parts_ltr[i].1.clone().unwrap_or(Combinator::Descendant)
        };
        parts.push((parts_ltr[i].0.clone(), combinator));
    }
    let specificity = parts
        .iter()
        .map(|(c, _)| c.specificity())
        .fold(0u32, |acc, s| {
            let a = ((acc >> 20) + (s >> 20)).min(0x3ff);
            let b = (((acc >> 10) & 0x3ff) + ((s >> 10) & 0x3ff)).min(0x3ff);
            let c = ((acc & 0x3ff) + (s & 0x3ff)).min(0x3ff);
            (a << 20) | (b << 10) | c
        });
    Ok(Selector { parts, specificity })
}

fn parse_compound<'i>(input: &mut Parser<'i>) -> PResult<(Compound, bool)> {
    let mut c = Compound::default();
    let mut first = true;
    let mut consumed = false;
    loop {
        let state = input.state();
        let location = input.current_source_location();
        let token = match input.next_including_whitespace() {
            Ok(t) => t.clone(),
            Err(_) => break,
        };
        match token {
            Token::Ident(ref name) if first => c.name = Some(name.to_string()),
            Token::Delim('*') if first => {}
            // `#noren` is an alias of `#waybar` (NORE-130), so noren-specific sheets read naturally.
            Token::IDHash(ref id) if &**id == "noren" => c.ids.push("waybar".into()),
            Token::IDHash(ref id) => c.ids.push(id.to_string()),
            Token::Hash(ref id) => {
                // `#123abc` isn't a valid ID token; GTK widget names can't start with a digit.
                return Err(custom(location, format!("invalid id selector `#{id}`")));
            }
            Token::Delim('.') => {
                let class = input
                    .expect_ident()
                    .map_err(|_| custom(location, "expected a class name after `.`"))?;
                c.classes.push(class.to_string());
            }
            Token::Colon => {
                let location = input.current_source_location();
                match input.next_including_whitespace()?.clone() {
                    Token::Ident(ref p) => c.pseudos.push(simple_pseudo(p, location)?),
                    Token::Function(ref f) => {
                        let f = f.to_ascii_lowercase();
                        let p = input.parse_nested_block(|i| functional_pseudo(&f, i))?;
                        c.pseudos.push(p);
                    }
                    Token::Colon => {
                        return Err(custom(location, "pseudo-elements (`::`) are not supported"))
                    }
                    t => {
                        return Err(custom(
                            location,
                            format!("expected a pseudo-class, found {t:?}"),
                        ))
                    }
                }
            }
            _ => {
                input.reset(&state);
                break;
            }
        }
        first = false;
        consumed = true;
    }
    Ok((c, consumed))
}

fn simple_pseudo(name: &str, location: cssparser::SourceLocation) -> PResult<Pseudo> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "hover" => Pseudo::State(state::HOVER),
        "active" => Pseudo::State(state::ACTIVE),
        "focus" | "focus-visible" | "focus-within" => Pseudo::State(state::FOCUS),
        "checked" => Pseudo::State(state::CHECKED),
        "disabled" => Pseudo::State(state::DISABLED),
        "backdrop" => Pseudo::Never,
        "first-child" => Pseudo::FirstChild,
        "last-child" => Pseudo::LastChild,
        "only-child" => Pseudo::OnlyChild,
        // GTK 3 also has :link :visited :selected :indeterminate :drop(active): never true in a bar.
        "link" | "visited" | "selected" | "indeterminate" | "drop" => Pseudo::Never,
        other => {
            return Err(custom(
                location,
                format!("unsupported pseudo-class `:{other}`"),
            ))
        }
    })
}

fn functional_pseudo<'i>(name: &str, input: &mut Parser<'i>) -> PResult<Pseudo> {
    let location = input.current_source_location();
    match name {
        "nth-child" | "nth-last-child" => {
            let (a, b) = cssparser::parse_nth(input)?;
            Ok(if name == "nth-child" {
                Pseudo::NthChild(a, b)
            } else {
                Pseudo::NthLastChild(a, b)
            })
        }
        "not" => {
            let list = input.parse_comma_separated(|i| {
                i.skip_whitespace();
                let (c, consumed) = parse_compound(i)?;
                i.skip_whitespace();
                if !consumed {
                    return Err(custom(location, ":not() takes simple selectors"));
                }
                Ok(c)
            })?;
            Ok(Pseudo::Not(list))
        }
        other => Err(custom(
            location,
            format!("unsupported pseudo-class `:{other}()`"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(s: &str) -> Vec<Selector> {
        let mut p = Parser::new(s);
        parse_selector_list(&mut p).unwrap_or_else(|e| panic!("{s}: {e:?}"))
    }

    fn sel_err(s: &str) -> bool {
        let mut p = Parser::new(s);
        parse_selector_list(&mut p).is_err()
    }

    /// window#waybar.top > box > box.modules-left > widget > box#workspaces > button.focused > label
    fn tree() -> (StyleTree, Vec<NodeId>) {
        let mut t = StyleTree::new();
        let w = t.add_root("window");
        t.set_id(w, Some("waybar"));
        t.set_classes(w, &["top"]);
        let main = t.append(w, "box");
        let left = t.append(main, "box");
        t.set_classes(left, &["modules-left"]);
        let widget = t.append(left, "widget");
        let ws = t.append(widget, "box");
        t.set_id(ws, Some("workspaces"));
        let b1 = t.append(ws, "button");
        let b2 = t.append(ws, "button");
        t.set_classes(b2, &["focused"]);
        let label = t.append(b2, "label");
        let widget2 = t.append(left, "widget");
        let clock = t.append(widget2, "label");
        t.set_id(clock, Some("clock"));
        t.set_classes(clock, &["module"]);
        (
            t,
            vec![w, main, left, widget, ws, b1, b2, label, widget2, clock],
        )
    }

    #[test]
    fn matching() {
        let (mut t, n) = tree();
        let m = |t: &StyleTree, s: &str, node: NodeId| sel(s).iter().any(|x| x.matches(t, node));
        assert!(m(&t, "#workspaces button.focused", n[6]));
        assert!(!m(&t, "#workspaces button.focused", n[5]));
        assert!(m(&t, "window#waybar.top #workspaces button label", n[7]));
        assert!(m(
            &t,
            ".modules-left > widget:first-child > #workspaces",
            n[4]
        ));
        assert!(!m(
            &t,
            ".modules-left > widget:last-child > #workspaces",
            n[4]
        ));
        assert!(m(&t, "button + button", n[6]));
        assert!(m(&t, "button ~ button.focused", n[6]));
        assert!(!m(&t, "button + button", n[5]));
        assert!(m(&t, "button:nth-child(2n)", n[6]));
        assert!(m(&t, "button:not(.focused)", n[5]));
        assert!(!m(&t, "button:not(.focused)", n[6]));
        assert!(m(&t, "*", n[0]));
        assert!(m(&t, "window#noren", n[0]), "#noren aliases #waybar");
        assert!(m(&t, "#clock.module", n[9]));
        assert!(m(&t, "window > box", n[1]));
        assert!(
            !m(&t, "window > box.modules-left", n[2]),
            "not a direct child"
        );
        assert!(!m(&t, "#clock:hover", n[9]));
        t.set_state(n[9], state::HOVER, true);
        assert!(m(&t, "#clock:hover", n[9]));
        assert!(!m(&t, "#clock:backdrop", n[9]));
        // Selector lists: any one matching is enough.
        assert!(m(&t, "#battery, #clock", n[9]));
    }

    #[test]
    fn specificity() {
        let s = |x: &str| sel(x)[0].specificity;
        assert!(s("#clock") > s(".module.warning.critical"));
        assert!(s(".module") > s("label"));
        assert!(s("window#waybar #clock") > s("#clock"));
        assert_eq!(s("*"), 0);
        assert_eq!(s("#a:not(#b)"), 2 << 20);
        assert_eq!(s("#clock:hover"), (1 << 20) | (1 << 10));
    }

    #[test]
    fn invalid() {
        assert!(sel_err("button::after"));
        assert!(sel_err("#a >"));
        assert!(sel_err(":unknown-pseudo"));
        assert!(sel_err("a[href]"));
        assert!(sel_err(""));
    }

    #[test]
    fn keys() {
        assert_eq!(sel("#a .b")[0].key(), RuleKey::Class("b"));
        assert_eq!(sel("label#a.b")[0].key(), RuleKey::Id("a"));
        assert_eq!(sel("window label")[0].key(), RuleKey::Name("label"));
        assert_eq!(sel(":hover")[0].key(), RuleKey::Universal);
        assert!(sel("a + b")[0].has_sibling_combinator());
    }
}
