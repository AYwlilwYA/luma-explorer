//! Hierarchical TreeView (`luma-ui::tree_view`) —
//! Shared expandable/collapsible tree sidebar for `luma-files` (drives & folder hierarchy),
//! `luma-taskmgr` (process parent-child tree), and `luma-ui-studio`.
//!
//! Features:
//! - Smooth animated expand/collapse height & opacity transitions (children slide open/closed)
//! - Gliding `SlideIndicator` selection pill + elastic left accent indicator bar
//! - Animated rotating chevron arrows and vertical indent guides

use crate::motion::{SlideIndicator, SpringValue};
#[cfg(windows)]
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;
#[cfg(windows)]
use crate::widgets::TextStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeNodeIcon {
    Star,
    Drive,
    Folder,
    File,
    Process,
    Network,
}

#[derive(Debug, Clone)]
pub struct LumaTreeNode {
    pub id: &'static str,
    pub label: String,
    pub icon: TreeNodeIcon,
    pub badge: Option<String>,
    pub expanded: bool,
    pub children: Vec<LumaTreeNode>,
}

impl LumaTreeNode {
    pub fn leaf(id: &'static str, label: impl Into<String>, icon: TreeNodeIcon) -> Self {
        Self {
            id,
            label: label.into(),
            icon,
            badge: None,
            expanded: false,
            children: Vec::new(),
        }
    }

    pub fn branch(
        id: &'static str,
        label: impl Into<String>,
        icon: TreeNodeIcon,
        expanded: bool,
        children: Vec<LumaTreeNode>,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            icon,
            badge: None,
            expanded,
            children,
        }
    }

    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

#[derive(Debug, Clone)]
pub struct FlattenedTreeRow {
    pub id: &'static str,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
    pub label: String,
    pub icon: TreeNodeIcon,
    pub badge: Option<String>,
    /// Live animated vertical scale `0.0..=1.0` inherited from ancestor expand springs.
    pub visibility: f32,
    /// Live Y offset from the top of the tree list content area.
    pub y_offset: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeHitKind {
    Toggle,
    Select,
}

#[derive(Debug, Clone, Copy)]
pub struct TreeHit {
    pub id: &'static str,
    pub kind: TreeHitKind,
    pub rect: RectF,
}

pub struct LumaTreeView {
    pub roots: Vec<LumaTreeNode>,
    pub selected_id: &'static str,
    pub hovered_id: Option<&'static str>,
    pub row_height: f32,
    pub indent_px: f32,
    expand_springs: Vec<(&'static str, SpringValue)>,
    pub selection_indicator: SlideIndicator,
}

impl LumaTreeView {
    pub fn new(roots: Vec<LumaTreeNode>, selected_id: &'static str) -> Self {
        let mut tv = Self {
            roots,
            selected_id,
            hovered_id: None,
            row_height: 30.0,
            indent_px: 16.0,
            expand_springs: Vec::new(),
            selection_indicator: SlideIndicator::new(6.0, 28.0),
        };
        tv.sync_springs(true);
        tv.sync_selection_indicator(true);
        tv
    }

    pub fn sample_file_explorer() -> Self {
        let roots = vec![
            LumaTreeNode::branch(
                "quick",
                "快速访问",
                TreeNodeIcon::Star,
                true,
                vec![
                    LumaTreeNode::leaf("desktop", "桌面", TreeNodeIcon::Folder),
                    LumaTreeNode::leaf("downloads", "下载", TreeNodeIcon::Folder).with_badge("12"),
                    LumaTreeNode::leaf("docs", "文档", TreeNodeIcon::Folder),
                ],
            ),
            LumaTreeNode::branch(
                "this_pc",
                "此电脑",
                TreeNodeIcon::Drive,
                true,
                vec![
                    LumaTreeNode::branch(
                        "drive_c",
                        "系统 (C:)",
                        TreeNodeIcon::Drive,
                        false,
                        vec![
                            LumaTreeNode::leaf("c_users", "Users", TreeNodeIcon::Folder),
                            LumaTreeNode::leaf("c_prog", "Program Files", TreeNodeIcon::Folder),
                        ],
                    )
                    .with_badge("68%"),
                    LumaTreeNode::branch(
                        "drive_d",
                        "工作盘 (D:)",
                        TreeNodeIcon::Drive,
                        true,
                        vec![
                            LumaTreeNode::leaf("d_shell", "my-shell", TreeNodeIcon::Folder),
                            LumaTreeNode::leaf("d_assets", "DesignAssets", TreeNodeIcon::Folder),
                        ],
                    )
                    .with_badge("42%"),
                ],
            ),
            LumaTreeNode::leaf("network", "网络位置", TreeNodeIcon::Network),
        ];
        Self::new(roots, "downloads")
    }

    pub fn sample_process_tree() -> Self {
        let roots = vec![
            LumaTreeNode::branch(
                "proc_shell",
                "shell-host.exe",
                TreeNodeIcon::Process,
                true,
                vec![
                    LumaTreeNode::leaf("proc_files", "luma-files.exe", TreeNodeIcon::Process)
                        .with_badge("1.4%"),
                    LumaTreeNode::leaf("proc_studio", "luma-ui-studio.exe", TreeNodeIcon::Process)
                        .with_badge("0.8%"),
                    LumaTreeNode::leaf("proc_tray", "tray-bridge.exe", TreeNodeIcon::Process)
                        .with_badge("0.1%"),
                ],
            )
            .with_badge("2.3%"),
            LumaTreeNode::branch(
                "proc_code",
                "Code.exe",
                TreeNodeIcon::Process,
                false,
                vec![
                    LumaTreeNode::leaf("proc_ra", "rust-analyzer.exe", TreeNodeIcon::Process)
                        .with_badge("4.2%"),
                    LumaTreeNode::leaf("proc_rg", "rg.exe", TreeNodeIcon::Process)
                        .with_badge("0.0%"),
                ],
            )
            .with_badge("6.1%"),
        ];
        Self::new(roots, "proc_files")
    }

    /// Flattens the tree with live animated expand/collapse visibility & Y positions.
    pub fn flatten(&self) -> Vec<FlattenedTreeRow> {
        let mut out = Vec::new();
        let mut y_acc = 6.0f32;
        for root in &self.roots {
            self.flatten_node(root, 0, 1.0, &mut y_acc, &mut out);
        }
        out
    }

    fn flatten_node(
        &self,
        node: &LumaTreeNode,
        depth: usize,
        vis: f32,
        y_acc: &mut f32,
        out: &mut Vec<FlattenedTreeRow>,
    ) {
        if vis <= 0.02 {
            return;
        }
        let has_children = !node.children.is_empty();
        out.push(FlattenedTreeRow {
            id: node.id,
            depth,
            has_children,
            expanded: node.expanded,
            label: node.label.clone(),
            icon: node.icon,
            badge: node.badge.clone(),
            visibility: vis,
            y_offset: *y_acc,
        });
        *y_acc += self.row_height * vis;
        if has_children {
            let child_t = self.expand_progress(node.id).clamp(0.0, 1.0);
            let child_vis = vis * child_t;
            if child_vis > 0.02 {
                for child in &node.children {
                    self.flatten_node(child, depth + 1, child_vis, y_acc, out);
                }
            }
        }
    }

    pub fn toggle_expand(&mut self, id: &str) -> bool {
        let changed = Self::toggle_in(&mut self.roots, id);
        if changed {
            self.sync_springs(false);
            self.sync_selection_indicator(false);
        }
        changed
    }

    fn toggle_in(nodes: &mut [LumaTreeNode], id: &str) -> bool {
        for n in nodes {
            if n.id == id && !n.children.is_empty() {
                n.expanded = !n.expanded;
                return true;
            }
            if Self::toggle_in(&mut n.children, id) {
                return true;
            }
        }
        false
    }

    pub fn select(&mut self, id: &'static str) {
        self.selected_id = id;
        self.sync_selection_indicator(false);
    }

    fn sync_selection_indicator(&mut self, snap: bool) {
        let rows = self.flatten();
        if let Some(r) = rows.iter().find(|r| r.id == self.selected_id) {
            if snap {
                self.selection_indicator.snap(r.y_offset, self.row_height - 2.0);
            } else {
                self.selection_indicator.set_target(r.y_offset, self.row_height - 2.0);
            }
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut active = false;
        for (_, sp) in &mut self.expand_springs {
            if sp.step(dt) {
                active = true;
            }
        }
        if active {
            // Keep selection indicator smoothly riding along as rows above expand/collapse
            self.sync_selection_indicator(false);
        }
        if self.selection_indicator.tick(dt) {
            active = true;
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        self.expand_springs.iter().any(|(_, s)| !s.is_settled())
            || self.selection_indicator.is_animating()
    }

    fn sync_springs(&mut self, snap: bool) {
        let mut targets = Vec::new();
        Self::collect_branch_states(&self.roots, &mut targets);
        for (id, expanded) in targets {
            let tgt = if expanded { 1.0 } else { 0.0 };
            if let Some((_, sp)) = self.expand_springs.iter_mut().find(|(k, _)| *k == id) {
                sp.set_target(tgt);
                if snap {
                    sp.snap(tgt);
                }
            } else {
                let mut sp = SpringValue::snappy(tgt);
                if snap {
                    sp.snap(tgt);
                }
                self.expand_springs.push((id, sp));
            }
        }
    }

    fn collect_branch_states(nodes: &[LumaTreeNode], out: &mut Vec<(&'static str, bool)>) {
        for n in nodes {
            if !n.children.is_empty() {
                out.push((n.id, n.expanded));
                Self::collect_branch_states(&n.children, out);
            }
        }
    }

    pub fn expand_progress(&self, id: &str) -> f32 {
        self.expand_springs
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, s)| s.value)
            .unwrap_or(0.0)
    }

    pub fn hit_test(&self, bounds: RectF, px: f32, py: f32) -> Option<TreeHit> {
        if !bounds.contains(px, py) {
            return None;
        }
        let rows = self.flatten();
        for row in rows {
            if row.visibility < 0.5 {
                continue;
            }
            let ry = bounds.y + row.y_offset;
            if ry + self.row_height > bounds.bottom() - 2.0 {
                break;
            }
            let r = RectF::new(bounds.x + 4.0, ry, bounds.w - 8.0, self.row_height - 2.0);
            if r.contains(px, py) {
                let chevron_x = r.x + 8.0 + row.depth as f32 * self.indent_px;
                let kind = if row.has_children && px <= chevron_x + 18.0 {
                    TreeHitKind::Toggle
                } else {
                    TreeHitKind::Select
                };
                return Some(TreeHit {
                    id: row.id,
                    kind,
                    rect: r,
                });
            }
        }
        None
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    /// Renders a hierarchical `LumaTreeView` with smooth animated expand/collapse slide,
    /// gliding selection pill (`SlideIndicator`), indent guides, and animated chevrons.
    pub fn draw_tree_view(
        &self,
        bounds: RectF,
        tree: &LumaTreeView,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
        alpha: f32,
    ) {
        self.fill_rounded(bounds, 10.0, palette.sidebar_bg.mul_alpha(0.86 * alpha));
        self.stroke_rounded(bounds, 10.0, 1.0, palette.card_border.mul_alpha(0.75 * alpha));

        self.push_clip(bounds.inset(2.0, 2.0));
        let rows = tree.flatten();

        // Gliding active selection pill + elastic Fluent left accent bar (same physics as Start Menu!)
        let sel_visible = rows.iter().any(|r| r.id == tree.selected_id && r.visibility > 0.25);
        if sel_visible {
            let sel_r = RectF::new(
                bounds.x + 4.0,
                bounds.y + tree.selection_indicator.pos.value,
                bounds.w - 8.0,
                tree.selection_indicator.extent.value.max(24.0),
            );
            self.fill_rounded(sel_r, 7.0, palette.accent.mul_alpha(0.18 * alpha));
            self.stroke_rounded(sel_r, 7.0, 1.0, palette.accent.mul_alpha(0.36 * alpha));
            let pill = RectF::new(sel_r.x + 2.0, sel_r.y + 6.0, 3.0, (sel_r.h - 12.0).max(8.0));
            self.fill_rounded(pill, 1.5, palette.accent.mul_alpha(alpha));
        }

        for row in rows {
            let vis = row.visibility.clamp(0.0, 1.0);
            let ry = bounds.y + row.y_offset;
            if ry > bounds.bottom() {
                break;
            }
            let row_h = (tree.row_height - 2.0) * vis;
            let r = RectF::new(bounds.x + 4.0, ry, bounds.w - 8.0, row_h.max(1.0));
            let is_selected = row.id == tree.selected_id;
            let is_hovered = vis > 0.7
                && (cursor.map(|(x, y)| r.contains(x, y)).unwrap_or(false)
                    || tree.hovered_id == Some(row.id));
            let row_alpha = alpha * vis;

            // Vertical indent guides for nested levels
            for d in 0..row.depth {
                let gx = r.x + 13.0 + d as f32 * tree.indent_px;
                self.draw_line(
                    gx,
                    ry - 1.0,
                    gx,
                    ry + tree.row_height * vis - 1.0,
                    1.0,
                    palette.card_border.mul_alpha(0.45 * row_alpha),
                );
            }

            if !is_selected && is_hovered {
                self.fill_rounded(r, 7.0, palette.card_hover.mul_alpha(0.72 * row_alpha));
            }
            if vis > 0.75 {
                self.draw_proximity_reveal(r, 7.0, palette, row_alpha, true);
            }

            let base_x = r.x + 10.0 + row.depth as f32 * tree.indent_px;
            let cy = r.y + r.h * 0.5;

            if row.has_children {
                let t = tree.expand_progress(row.id).clamp(0.0, 1.0);
                let angle = t * std::f32::consts::FRAC_PI_2;
                self.draw_chevron(
                    base_x + 4.0,
                    cy,
                    3.6,
                    angle,
                    1.4,
                    palette.text_secondary.mul_alpha(row_alpha),
                );
            }

            // Icon glyph
            let icon_x = base_x + 16.0;
            let icon_col = if is_selected {
                palette.accent.mul_alpha(row_alpha)
            } else {
                match row.icon {
                    TreeNodeIcon::Star => Rgba::new(0.95, 0.74, 0.28, row_alpha),
                    TreeNodeIcon::Drive => Rgba::new(0.42, 0.72, 0.98, row_alpha),
                    TreeNodeIcon::Folder => Rgba::new(0.92, 0.76, 0.36, row_alpha),
                    TreeNodeIcon::Process => Rgba::new(0.44, 0.84, 0.62, row_alpha),
                    TreeNodeIcon::Network => Rgba::new(0.64, 0.58, 0.96, row_alpha),
                    TreeNodeIcon::File => palette.text_secondary.mul_alpha(row_alpha),
                }
            };
            self.draw_tree_icon(icon_x, cy, row.icon, icon_col);

            // Label
            let badge_w = if row.badge.is_some() { 44.0 } else { 0.0 };
            let text_x = icon_x + 14.0;
            let text_rect = RectF::new(
                text_x,
                r.y + (r.h - 18.0) * 0.5,
                (r.right() - text_x - badge_w - 6.0).max(20.0),
                18.0,
            );
            let fg = if is_selected {
                palette.accent.mul_alpha(row_alpha)
            } else {
                palette.text_secondary.mul_alpha(row_alpha)
            };
            self.draw_text(
                &row.label,
                text_rect,
                if is_selected {
                    TextStyle::BodyBold
                } else {
                    TextStyle::Body
                },
                fg,
            );

            if let Some(badge) = &row.badge {
                let br = RectF::new(r.right() - 42.0, r.y + (r.h - 18.0) * 0.5, 36.0, 18.0);
                self.fill_rounded(br, 6.0, palette.card_bg.mul_alpha(0.75 * row_alpha));
                self.draw_text_centered(
                    badge,
                    br,
                    TextStyle::Caption,
                    palette.text_secondary.mul_alpha(row_alpha),
                );
            }
        }
        self.pop_clip();
    }

    fn draw_tree_icon(&self, cx: f32, cy: f32, icon: TreeNodeIcon, col: Rgba) {
        match icon {
            TreeNodeIcon::Folder => {
                self.fill_rounded(RectF::new(cx - 5.5, cy - 3.5, 11.0, 8.0), 2.0, col);
                self.fill_rounded(RectF::new(cx - 5.5, cy - 5.2, 5.2, 2.5), 1.0, col);
            }
            TreeNodeIcon::Drive => {
                self.stroke_rounded(RectF::new(cx - 6.0, cy - 3.5, 12.0, 7.0), 2.0, 1.3, col);
                self.fill_rounded(RectF::new(cx + 2.0, cy - 0.8, 2.0, 2.0), 1.0, col);
            }
            TreeNodeIcon::Star => {
                self.draw_line(cx, cy - 5.0, cx, cy + 5.0, 1.4, col);
                self.draw_line(cx - 4.5, cy, cx + 4.5, cy, 1.4, col);
                self.draw_line(cx - 3.2, cy - 3.2, cx + 3.2, cy + 3.2, 1.2, col);
                self.draw_line(cx - 3.2, cy + 3.2, cx + 3.2, cy - 3.2, 1.2, col);
            }
            TreeNodeIcon::Process => {
                self.stroke_rounded(RectF::new(cx - 4.5, cy - 4.5, 9.0, 9.0), 2.0, 1.3, col);
                self.fill_rounded(RectF::new(cx - 2.0, cy - 2.0, 4.0, 4.0), 1.0, col);
            }
            TreeNodeIcon::Network => {
                self.stroke_rounded(RectF::new(cx - 5.0, cy - 5.0, 10.0, 10.0), 5.0, 1.3, col);
                self.draw_line(cx - 4.5, cy, cx + 4.5, cy, 1.1, col);
                self.draw_line(cx, cy - 4.5, cx, cy + 4.5, 1.1, col);
            }
            TreeNodeIcon::File => {
                self.stroke_rounded(RectF::new(cx - 4.0, cy - 5.0, 8.0, 10.0), 1.5, 1.3, col);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_flatten_and_animated_toggle_expand_works() {
        let mut tv = LumaTreeView::sample_file_explorer();
        let initial_count = tv.flatten().len();
        assert!(initial_count >= 9);
        assert!(tv.toggle_expand("quick"));
        for _ in 0..45 {
            tv.step(0.016);
        }
        let collapsed_count = tv.flatten().len();
        assert_eq!(collapsed_count, initial_count - 3);
        assert!(tv.toggle_expand("quick"));
        for _ in 0..45 {
            tv.step(0.016);
        }
        assert_eq!(tv.flatten().len(), initial_count);
    }
}
