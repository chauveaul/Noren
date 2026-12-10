//! The style node tree: the same element names, IDs and classes waybar's GTK widgets expose to
//! CSS (`window#waybar > box > box.modules-left > widget > label#clock.module`). See
//! `docs/css-nodes.md` for the per-module spec.

pub type NodeId = usize;

/// Pseudo-class state bits.
pub mod state {
    pub const HOVER: u8 = 1;
    pub const ACTIVE: u8 = 1 << 1;
    pub const FOCUS: u8 = 1 << 2;
    pub const CHECKED: u8 = 1 << 3;
    pub const BACKDROP: u8 = 1 << 4;
    pub const DISABLED: u8 = 1 << 5;
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub state: u8,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    dirty: bool,
    alive: bool,
}

/// An arena of style nodes. Node ids are stable until the node is removed.
#[derive(Clone, Debug, Default)]
pub struct StyleTree {
    nodes: Vec<Node>,
    free: Vec<NodeId>,
    /// Set when the stylesheet uses `+`/`~`: a change then also restyles later siblings.
    pub sibling_sensitive: bool,
}

impl StyleTree {
    pub fn new() -> Self {
        Self::default()
    }

    fn alloc(&mut self, name: &str, parent: Option<NodeId>) -> NodeId {
        let node = Node {
            name: name.to_string(),
            parent,
            dirty: true,
            alive: true,
            ..Default::default()
        };
        if let Some(id) = self.free.pop() {
            self.nodes[id] = node;
            id
        } else {
            self.nodes.push(node);
            self.nodes.len() - 1
        }
    }

    /// Create a parentless node (a bar's `window`, or a tooltip's root).
    pub fn add_root(&mut self, name: &str) -> NodeId {
        self.alloc(name, None)
    }

    pub fn append(&mut self, parent: NodeId, name: &str) -> NodeId {
        let id = self.alloc(name, Some(parent));
        self.nodes[parent].children.push(id);
        self.after_structure_change(parent);
        id
    }

    /// Remove a node and its subtree.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id].parent {
            self.nodes[p].children.retain(|&c| c != id);
            self.after_structure_change(p);
        }
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            stack.extend(std::mem::take(&mut self.nodes[n].children));
            self.nodes[n] = Node::default();
            self.free.push(n);
        }
    }

    fn after_structure_change(&mut self, parent: NodeId) {
        // :first-child/:last-child/:nth-child of every child may change.
        for c in self.nodes[parent].children.clone() {
            self.mark_dirty(c);
        }
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn is_alive(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(|n| n.alive)
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    /// Number of node slots (live and freed): an upper bound for `NodeId`s, to size side tables.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    /// Siblings, counting hidden ones too (GTK does).
    pub fn index_in_parent(&self, id: NodeId) -> (usize, usize) {
        match self.nodes[id].parent {
            Some(p) => {
                let siblings = &self.nodes[p].children;
                (
                    siblings.iter().position(|&c| c == id).unwrap_or(0),
                    siblings.len(),
                )
            }
            None => (0, 1),
        }
    }

    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.nodes[id].parent?;
        let (i, _) = self.index_in_parent(id);
        i.checked_sub(1).map(|j| self.nodes[p].children[j])
    }

    pub fn set_id(&mut self, node: NodeId, id: Option<&str>) {
        let new = id.map(str::to_string);
        if self.nodes[node].id != new {
            self.nodes[node].id = new;
            self.changed(node);
        }
    }

    pub fn set_classes<S: AsRef<str>>(&mut self, node: NodeId, classes: &[S]) {
        let new: Vec<String> = classes.iter().map(|c| c.as_ref().to_string()).collect();
        if self.nodes[node].classes != new {
            self.nodes[node].classes = new;
            self.changed(node);
        }
    }

    pub fn add_class(&mut self, node: NodeId, class: &str) {
        if !self.has_class(node, class) {
            self.nodes[node].classes.push(class.to_string());
            self.changed(node);
        }
    }

    pub fn remove_class(&mut self, node: NodeId, class: &str) {
        let before = self.nodes[node].classes.len();
        self.nodes[node].classes.retain(|c| c != class);
        if self.nodes[node].classes.len() != before {
            self.changed(node);
        }
    }

    pub fn has_class(&self, node: NodeId, class: &str) -> bool {
        self.nodes[node].classes.iter().any(|c| c == class)
    }

    pub fn set_state(&mut self, node: NodeId, bit: u8, on: bool) {
        let s = self.nodes[node].state;
        let new = if on { s | bit } else { s & !bit };
        if new != s {
            self.nodes[node].state = new;
            self.changed(node);
        }
    }

    fn changed(&mut self, node: NodeId) {
        self.mark_dirty(node);
        if self.sibling_sensitive {
            if let Some(p) = self.nodes[node].parent {
                let (i, _) = self.index_in_parent(node);
                for j in i + 1..self.nodes[p].children.len() {
                    let c = self.nodes[p].children[j];
                    self.mark_dirty(c);
                }
            }
        }
    }

    /// Mark a node and its subtree as needing a restyle.
    pub fn mark_dirty(&mut self, node: NodeId) {
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            self.nodes[n].dirty = true;
            stack.extend(self.nodes[n].children.iter().copied());
        }
    }

    pub fn mark_all_dirty(&mut self) {
        for n in self.nodes.iter_mut().filter(|n| n.alive) {
            n.dirty = true;
        }
    }

    pub fn is_dirty(&self, node: NodeId) -> bool {
        self.nodes[node].dirty
    }

    pub fn clear_dirty(&mut self, node: NodeId) {
        self.nodes[node].dirty = false;
    }

    /// Every live node, parents before children (pre-order from each root).
    pub fn preorder(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        for root in
            (0..self.nodes.len()).filter(|&i| self.nodes[i].alive && self.nodes[i].parent.is_none())
        {
            let mut stack = vec![root];
            while let Some(n) = stack.pop() {
                out.push(n);
                stack.extend(self.nodes[n].children.iter().rev().copied());
            }
        }
        out
    }

    /// `window#waybar.top > box` style path, for diagnostics and `noren msg inspect`.
    pub fn describe(&self, node: NodeId) -> String {
        let n = &self.nodes[node];
        let mut s = n.name.clone();
        if let Some(id) = &n.id {
            s.push('#');
            s.push_str(id);
        }
        for c in &n.classes {
            s.push('.');
            s.push_str(c);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_and_dirty() {
        let mut t = StyleTree::new();
        let w = t.add_root("window");
        let a = t.append(w, "label");
        let b = t.append(w, "label");
        assert_eq!(t.index_in_parent(b), (1, 2));
        assert_eq!(t.prev_sibling(b), Some(a));
        for n in t.preorder() {
            t.clear_dirty(n);
        }
        t.add_class(a, "warning");
        assert!(t.is_dirty(a) && !t.is_dirty(b));
        t.sibling_sensitive = true;
        t.clear_dirty(a);
        t.set_state(a, state::HOVER, true);
        assert!(t.is_dirty(a) && t.is_dirty(b));
        t.remove(a);
        assert_eq!(t.children(w), &[b]);
        let c = t.append(w, "label");
        assert_eq!(c, a, "slot reused");
        assert_eq!(t.preorder(), vec![w, b, c]);
    }
}
