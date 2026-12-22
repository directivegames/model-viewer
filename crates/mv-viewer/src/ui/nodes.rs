//! The node hierarchy card in the details panel. Picking a node selects
//! it (everything under it is highlighted in the view); a part clicked in
//! the view selects its node here, opening the tree down to it.

use egui::text::LayoutJob;
use egui::{FontId, RichText, TextFormat, Ui};

use super::UiAction;
use super::list::plural;
use super::style;
use super::widgets::card_with_state;

/// Rows taller than this scroll.
const MAX_HEIGHT: f32 = 320.0;
/// Deeper trees are cut off (and cycles stopped).
const MAX_DEPTH: usize = 256;

/// The model's node tree, as the card shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeTree {
    pub nodes: Vec<NodeEntry>,
    /// The shown scene's root nodes.
    pub roots: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeEntry {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Draws (mesh primitives) the node itself places.
    pub parts: usize,
}

impl NodeTree {
    pub fn new(scene: &mv_core::Scene) -> NodeTree {
        let mut parts = vec![0usize; scene.nodes.len()];
        for inst in &scene.instances {
            if let (Some(p), Some(mesh)) = (parts.get_mut(inst.node), scene.meshes.get(inst.mesh)) {
                *p += mesh.primitives.len();
            }
        }
        let nodes = scene
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| NodeEntry {
                name: n
                    .name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("Node {i}")),
                parent: n.parent,
                children: n.children.clone(),
                parts: parts[i],
            })
            .collect();
        NodeTree {
            nodes,
            roots: scene.roots.clone(),
        }
    }

    /// Whether each node is an ancestor of `node` (not counting itself).
    fn ancestors(&self, node: usize) -> Vec<bool> {
        let mut out = vec![false; self.nodes.len()];
        let mut at = self.nodes.get(node).and_then(|n| n.parent);
        let mut steps = 0;
        while let Some(p) = at {
            if p >= out.len() || out[p] || steps > MAX_DEPTH {
                break;
            }
            out[p] = true;
            at = self.nodes[p].parent;
            steps += 1;
        }
        out
    }
}

/// What the rows need while being drawn.
struct Rows<'a> {
    tree: &'a NodeTree,
    selected: Option<usize>,
    /// Ancestors to open, and whether to scroll to the selection: it
    /// changed since the last frame.
    reveal: Option<Vec<bool>>,
    actions: &'a mut Vec<UiAction>,
    /// The rows shown, top to bottom (for Up / Down).
    visible: Vec<usize>,
    /// Left (< 0) / Right (> 0) on the selected node.
    fold: i32,
    /// The view follows a list, not this selection: drawn grey.
    inactive: bool,
}

/// Arrow keys for the tree, applied in the next frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeKeys {
    /// Up / Down: move the selection that many shown rows.
    pub step: i32,
    /// Left (< 0): close the selected node, or go to its parent. Right
    /// (> 0): open it, or go to its first child.
    pub fold: i32,
}

/// Draws the card, applying `keys` to the selection. An `inactive`
/// selection (the view follows a list) is drawn grey.
pub fn show(
    ui: &mut Ui,
    tree: &NodeTree,
    selected: Option<usize>,
    inactive: bool,
    keys: TreeKeys,
    actions: &mut Vec<UiAction>,
) {
    let look = style::look(ui.ctx());
    let step = keys.step;
    if tree.roots.is_empty() {
        return;
    }
    // Open the tree to a newly selected node (clicked in the view).
    let seen_id = ui.make_persistent_id("nodes_last_selected");
    let seen: Option<Option<usize>> = ui.data(|d| d.get_temp(seen_id));
    let changed = seen != Some(selected);
    ui.data_mut(|d| d.insert_temp(seen_id, selected));
    let reveal = match selected {
        Some(n) if changed => Some(tree.ancestors(n)),
        _ => None,
    };
    let title = format!("Nodes · {}", tree.nodes.len());
    card_with_state(ui, &title, "Nodes", true, |ui| {
        let mut rows = Rows {
            tree,
            selected,
            reveal,
            actions,
            visible: Vec::new(),
            fold: keys.fold,
            inactive,
        };
        egui::ScrollArea::vertical()
            .max_height(MAX_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.spacing_mut().item_spacing.y = 1.0;
                for &r in &tree.roots {
                    rows.node(ui, r, 0);
                }
            });
        if step != 0
            && let Some(next) = step_in(&rows.visible, selected, step)
        {
            rows.actions.push(UiAction::SelectNode(Some(next)));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new("Click a node to highlight it")
                .size(11.5)
                .color(look.muted),
        );
    });
}

impl Rows<'_> {
    fn node(&mut self, ui: &mut Ui, n: usize, depth: usize) {
        let Some(node) = self.tree.nodes.get(n) else {
            return;
        };
        if depth > MAX_DEPTH {
            return;
        }
        let keyed = self.fold != 0 && self.selected == Some(n);
        if node.children.is_empty() {
            // Left on a leaf goes to its parent.
            if keyed
                && self.fold < 0
                && let Some(parent) = node.parent
            {
                self.actions.push(UiAction::SelectNode(Some(parent)));
            }
            ui.horizontal(|ui| {
                // Where the open/close arrow would be.
                ui.add_space(ui.spacing().icon_width + ui.spacing().item_spacing.x);
                self.row(ui, n);
            });
            return;
        }
        let id = ui.make_persistent_id(("node", n));
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            depth == 0,
        );
        if self.reveal.as_ref().is_some_and(|r| r[n]) {
            state.set_open(true);
        }
        if keyed {
            match (self.fold > 0, state.is_open()) {
                (true, false) => state.set_open(true),
                (true, true) => self
                    .actions
                    .push(UiAction::SelectNode(Some(node.children[0]))),
                (false, true) => state.set_open(false),
                (false, false) => {
                    if let Some(parent) = node.parent {
                        self.actions.push(UiAction::SelectNode(Some(parent)));
                    }
                }
            }
        }
        state.show_header(ui, |ui| self.row(ui, n)).body(|ui| {
            for &c in &node.children {
                self.node(ui, c, depth + 1);
            }
        });
    }

    fn row(&mut self, ui: &mut Ui, n: usize) {
        let look = style::look(ui.ctx());
        let node = &self.tree.nodes[n];
        let selected = self.selected == Some(n);
        self.visible.push(n);
        let mut job = LayoutJob::default();
        let color = if selected { look.strong } else { look.text };
        job.append(
            &node.name,
            0.0,
            TextFormat::simple(FontId::proportional(13.0), color),
        );
        if node.parts > 0 {
            job.append(
                &plural(node.parts, "part"),
                8.0,
                TextFormat::simple(FontId::proportional(11.5), look.muted),
            );
        }
        let fill = if self.inactive {
            look.inactive_selection
        } else {
            look.selection
        };
        let mut button = egui::Button::selectable(selected, job);
        if selected {
            button = button.fill(fill);
        }
        let response = ui.add(button);
        if selected && self.reveal.is_some() {
            response.scroll_to_me(Some(egui::Align::Center));
        }
        if response.clicked() {
            self.actions
                .push(UiAction::SelectNode((!selected).then_some(n)));
        }
    }
}

/// The row `delta` rows from `selected` among the shown `rows`, stopping at
/// the ends; with nothing selected (or it is hidden), Down picks the first
/// and Up the last.
fn step_in(rows: &[usize], selected: Option<usize>, delta: i32) -> Option<usize> {
    let last = rows.len().checked_sub(1)? as i64;
    let at = selected.and_then(|s| rows.iter().position(|&r| r == s));
    let i = match at {
        Some(i) => (i as i64 + i64::from(delta)).clamp(0, last),
        None if delta > 0 => 0,
        None => last,
    };
    Some(rows[i as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_through_the_shown_rows() {
        let rows = [4, 7, 2];
        assert_eq!(step_in(&rows, None, 1), Some(4));
        assert_eq!(step_in(&rows, None, -1), Some(2));
        assert_eq!(step_in(&rows, Some(7), 1), Some(2));
        assert_eq!(step_in(&rows, Some(2), 1), Some(2));
        assert_eq!(step_in(&rows, Some(4), -1), Some(4));
        assert_eq!(step_in(&rows, Some(9), 1), Some(4));
        assert_eq!(step_in(&[], None, 1), None);
    }

    #[test]
    fn builds_the_tree_with_parts() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/models/AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb");
        let options = mv_core::LoadOptions {
            images: mv_core::ImageSelection::None,
            ..Default::default()
        };
        let scene = mv_core::load_path(&path, &options).unwrap();
        let tree = NodeTree::new(&scene);
        assert_eq!(tree.nodes.len(), scene.nodes.len());
        let parts: usize = tree.nodes.iter().map(|n| n.parts).sum();
        assert_eq!(parts, 9);
        assert!(!tree.roots.is_empty());
    }

    #[test]
    fn ancestors_of_a_node() {
        let entry = |parent, children: Vec<usize>| NodeEntry {
            name: String::new(),
            parent,
            children,
            parts: 0,
        };
        let tree = NodeTree {
            nodes: vec![
                entry(None, vec![1]),
                entry(Some(0), vec![2]),
                entry(Some(1), vec![]),
            ],
            roots: vec![0],
        };
        assert_eq!(tree.ancestors(2), vec![true, true, false]);
        assert_eq!(tree.ancestors(0), vec![false, false, false]);
    }
}
