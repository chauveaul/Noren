//! Runs CSS transitions and `@keyframes` on a bar's styles (NORE-188..190). The cascade's
//! result stays the *base* style; around each relayout [`Animator::restore`] puts the base
//! styles back (so restyling compares against them) and [`Animator::apply`] writes the
//! animated styles for this instant. While anything runs, a ticker relayouts the bar ~30 times
//! a second.

use std::collections::HashMap;
use std::time::Instant;

use noren_css::anim::{self, Running};
use noren_css::computed::Animation;
use noren_css::{ComputedStyle, NodeId, StyleTree, Styler};

#[derive(Default)]
pub struct Animator {
    /// The cascade's styles of nodes currently shown animated.
    base: HashMap<NodeId, ComputedStyle>,
    animations: HashMap<NodeId, (Vec<Animation>, Instant)>,
    transitions: HashMap<NodeId, (Running, Instant, f32)>,
}

impl Animator {
    /// Puts the base styles back before a restyle. Returns the styles as they were shown, for
    /// transitions to start from.
    pub fn restore(
        &mut self,
        styles: &mut [Option<ComputedStyle>],
    ) -> HashMap<NodeId, ComputedStyle> {
        let mut shown = HashMap::new();
        for (n, b) in self.base.drain() {
            if let Some(slot) = styles.get_mut(n) {
                if let Some(s) = slot.replace(b) {
                    shown.insert(n, s);
                }
            }
        }
        shown
    }

    /// After a restyle: starts transitions for `changed` nodes (from what was shown), tracks
    /// animations, and writes this instant's styles. Returns whether anything is still
    /// running.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        styler: &Styler,
        tree: &StyleTree,
        styles: &mut [Option<ComputedStyle>],
        before: &[Option<ComputedStyle>],
        shown: &HashMap<NodeId, ComputedStyle>,
        changed: &[NodeId],
        reduce_motion: bool,
        now: Instant,
    ) -> bool {
        if !reduce_motion {
            for &n in changed {
                let (Some(Some(old)), Some(Some(new))) = (before.get(n), styles.get(n)) else {
                    continue;
                };
                let span = anim::transition_span(old, new);
                if span > 0.0 {
                    let from = shown.get(&n).unwrap_or(old).clone();
                    self.transitions.insert(
                        n,
                        (
                            Running {
                                from,
                                to: new.clone(),
                            },
                            now,
                            span,
                        ),
                    );
                }
            }
        }
        // Animations start when a node gains them and restart when they change.
        let live: Vec<NodeId> = tree.preorder();
        self.animations.retain(|n, _| live.contains(n));
        self.transitions.retain(|n, _| live.contains(n));
        for &n in &live {
            let Some(Some(s)) = styles.get(n) else {
                continue;
            };
            let wanted: Vec<Animation> = s
                .animations
                .iter()
                .filter(|a| styler.keyframes(&a.name).is_some())
                .cloned()
                .collect();
            if wanted.is_empty() {
                self.animations.remove(&n);
            } else if self.animations.get(&n).is_none_or(|(a, _)| *a != wanted) {
                self.animations.insert(n, (wanted, now));
            }
        }

        let mut running = false;
        let nodes: Vec<NodeId> = self
            .animations
            .keys()
            .chain(self.transitions.keys())
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for n in nodes {
            let Some(Some(base)) = styles.get(n).cloned() else {
                continue;
            };
            let mut shown = base.clone();
            if let Some((r, start, span)) = self.transitions.get(&n) {
                let t = now.duration_since(*start).as_secs_f32();
                if t >= *span {
                    self.transitions.remove(&n);
                } else {
                    shown = r.at(t);
                    running = true;
                }
            }
            if let Some((list, start)) = self.animations.get(&n) {
                let t = now.duration_since(*start).as_secs_f32();
                let parent = tree
                    .parent(n)
                    .and_then(|p| styles.get(p).cloned().flatten());
                for a in list.iter().filter(|a| !a.paused) {
                    if let Some(p) = anim::progress(a, t) {
                        if let Some(s) = styler.keyframe_style(&shown, parent.as_ref(), a, p) {
                            shown = s;
                        }
                    }
                    running |= !anim::finished(a, t);
                }
            }
            if shown != base {
                self.base.insert(n, base);
                styles[n] = Some(shown);
            }
        }
        running
    }
}
