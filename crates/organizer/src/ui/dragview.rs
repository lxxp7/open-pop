//! Pure drag-and-drop and view-preservation logic (testable without widgets).

use crate::layout::Uid;

pub const EDGE_ZONE: f64 = 48.0;
pub const MAX_SCROLL_SPEED: f64 = 900.0;
pub const HOVER_OPEN_MS: u64 = 600;

/// Scroll speed (px/s, negative toward the start) for a pointer at
/// `pos` in an area of length `extent`: zero beyond `zone` pixels from the
/// edge, proportional to edge proximity inside the zone (maximal at and
/// past the edge). If the area is shorter than twice `zone`, the nearest
/// edge wins.
pub fn edge_scroll_speed(pos: f64, extent: f64, zone: f64, max: f64) -> f64 {
    if extent <= 0.0 || zone <= 0.0 {
        return 0.0;
    }
    let to_start = pos;
    let to_end = extent - pos;
    if to_start <= to_end {
        if to_start < zone {
            return -max * ((zone - to_start) / zone).min(1.0);
        }
    } else if to_end < zone {
        return max * ((zone - to_end) / zone).min(1.0);
    }
    0.0
}

pub fn clamp_scroll(value: f64, upper: f64, page: f64) -> f64 {
    value.clamp(0.0, (upper - page).max(0.0))
}

pub fn page_index_after_rebuild(previous: Option<Uid>, pages: &[Uid]) -> usize {
    previous
        .and_then(|uid| pages.iter().position(|p| *p == uid))
        .unwrap_or(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    App,
    Folder,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverTarget {
    Page(Uid),
    Folder(Uid, Uid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverAction {
    ShowPage(Uid),
    Expand(Uid, Uid),
}

/// Hover-open decision. Reordering pages does not change page;
/// only a dragged app unfolds a collapsed folder.
pub fn hover_action(
    kind: DragKind,
    target: HoverTarget,
    current_page: Option<Uid>,
    folder_collapsed: bool,
) -> Option<HoverAction> {
    match (kind, target) {
        (DragKind::Page, _) => None,
        (_, HoverTarget::Page(page)) => {
            (current_page != Some(page)).then_some(HoverAction::ShowPage(page))
        }
        (DragKind::App, HoverTarget::Folder(page, folder)) => {
            folder_collapsed.then_some(HoverAction::Expand(page, folder))
        }
        (DragKind::Folder, HoverTarget::Folder(..)) => None,
    }
}

#[derive(Debug)]
pub struct HoverOpen {
    target: Option<HoverTarget>,
    since_ms: u64,
    fired: bool,
    delay_ms: u64,
}

impl HoverOpen {
    pub fn new(delay_ms: u64) -> Self {
        HoverOpen {
            target: None,
            since_ms: 0,
            fired: false,
            delay_ms,
        }
    }

    pub fn enter(&mut self, target: HoverTarget, now_ms: u64) {
        if self.target != Some(target) {
            self.target = Some(target);
            self.since_ms = now_ms;
            self.fired = false;
        }
    }

    /// The pointer leaves `target`. No effect if another target already took
    /// place (the order "enter" then "leave" is not guaranteed).
    pub fn leave(&mut self, target: HoverTarget) {
        if self.target == Some(target) {
            self.cancel();
        }
    }

    pub fn cancel(&mut self) {
        self.target = None;
        self.fired = false;
    }

    pub fn due(&mut self, now_ms: u64) -> Option<HoverTarget> {
        let target = self.target?;
        if self.fired || now_ms.saturating_sub(self.since_ms) < self.delay_ms {
            return None;
        }
        self.fired = true;
        Some(target)
    }

    pub fn is_hovering(&self) -> bool {
        self.target.is_some() && !self.fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: f64 = 48.0;
    const M: f64 = 900.0;

    #[test]
    fn no_scroll_away_from_the_edges() {
        assert_eq!(edge_scroll_speed(300.0, 600.0, Z, M), 0.0);
        assert_eq!(edge_scroll_speed(Z, 600.0, Z, M), 0.0);
        assert_eq!(edge_scroll_speed(600.0 - Z, 600.0, Z, M), 0.0);
    }

    #[test]
    fn speed_grows_with_proximity_to_the_edge() {
        let far = edge_scroll_speed(40.0, 600.0, Z, M);
        let near = edge_scroll_speed(10.0, 600.0, Z, M);
        assert!(far < 0.0 && near < far, "{far} {near}");
        assert_eq!(edge_scroll_speed(0.0, 600.0, Z, M), -M);
        assert_eq!(edge_scroll_speed(-30.0, 600.0, Z, M), -M);
        assert_eq!(edge_scroll_speed(24.0, 600.0, Z, M), -M / 2.0);
        assert_eq!(edge_scroll_speed(600.0, 600.0, Z, M), M);
        assert_eq!(edge_scroll_speed(576.0, 600.0, Z, M), M / 2.0);
    }

    #[test]
    fn short_areas_use_the_nearest_edge() {
        assert!(edge_scroll_speed(20.0, 60.0, Z, M) < 0.0);
        assert!(edge_scroll_speed(40.0, 60.0, Z, M) > 0.0);
        assert_eq!(edge_scroll_speed(5.0, 0.0, Z, M), 0.0);
    }

    #[test]
    fn scroll_is_clamped_to_the_content() {
        assert_eq!(clamp_scroll(500.0, 1000.0, 400.0), 500.0);
        assert_eq!(clamp_scroll(900.0, 1000.0, 400.0), 600.0);
        assert_eq!(clamp_scroll(-5.0, 1000.0, 400.0), 0.0);
        assert_eq!(clamp_scroll(50.0, 100.0, 400.0), 0.0);
    }

    #[test]
    fn the_page_is_kept_after_a_rebuild() {
        assert_eq!(page_index_after_rebuild(Some(7), &[3, 7, 9]), 1);
        assert_eq!(page_index_after_rebuild(Some(8), &[3, 7, 9]), 0);
        assert_eq!(page_index_after_rebuild(None, &[3, 7]), 0);
        assert_eq!(page_index_after_rebuild(Some(1), &[]), 0);
    }

    #[test]
    fn hovering_decides_what_opens() {
        use HoverAction::{Expand, ShowPage};
        let page = |p| HoverTarget::Page(p);
        let folder = |p, f| HoverTarget::Folder(p, f);
        let act = hover_action;
        assert_eq!(
            act(DragKind::App, page(2), Some(1), false),
            Some(ShowPage(2))
        );
        assert_eq!(act(DragKind::App, page(1), Some(1), false), None);
        assert_eq!(
            act(DragKind::Folder, page(2), Some(1), false),
            Some(ShowPage(2))
        );
        assert_eq!(act(DragKind::Page, page(2), Some(1), false), None);
        assert_eq!(
            act(DragKind::App, folder(1, 4), Some(1), true),
            Some(Expand(1, 4))
        );
        assert_eq!(act(DragKind::App, folder(1, 4), Some(1), false), None);
        assert_eq!(act(DragKind::Folder, folder(1, 4), Some(1), true), None);
    }

    #[test]
    fn hover_fires_once_after_the_delay() {
        let t = HoverTarget::Page(2);
        let mut h = HoverOpen::new(600);
        h.enter(t, 1000);
        assert!(h.is_hovering());
        assert_eq!(h.due(1599), None);
        assert_eq!(h.due(1600), Some(t));
        assert_eq!(h.due(2500), None);
        assert!(!h.is_hovering());
    }

    #[test]
    fn leaving_resets_the_hover() {
        let (a, b) = (HoverTarget::Page(1), HoverTarget::Folder(1, 2));
        let mut h = HoverOpen::new(600);
        h.enter(a, 0);
        h.leave(a);
        assert_eq!(h.due(10_000), None);
        // "enter" on b before "leave" a: the late leave is ignored.
        h.enter(a, 0);
        h.enter(b, 400);
        h.leave(a);
        assert_eq!(h.due(900), None);
        assert_eq!(h.due(1000), Some(b));
        h.enter(b, 1100);
        assert_eq!(h.due(2000), None);
        h.cancel();
        h.enter(b, 3000);
        assert_eq!(h.due(3600), Some(b));
    }
}
