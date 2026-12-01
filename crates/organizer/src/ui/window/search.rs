//! Search: filtering tiles, choosing the page that shows the results, activation.

use super::*;

/// Page to switch to in order to show results: `None` if the current
/// page already has some, otherwise the smallest index among `hit_pages`.
fn pick_page(
    current: Option<Uid>,
    hit_pages: &[Uid],
    index_of: impl Fn(Uid) -> Option<usize>,
) -> Option<usize> {
    if current.is_some_and(|c| hit_pages.contains(&c)) {
        return None;
    }
    hit_pages.iter().filter_map(|p| index_of(*p)).min()
}

impl Organizer {
    pub(super) fn on_search(self: &Rc<Self>, text: &str) {
        self.st.borrow_mut().filter = text.trim().to_lowercase();
        self.apply_filter();
    }

    pub(super) fn apply_filter(self: &Rc<Self>) {
        let jump = {
            let st = self.st.borrow();
            let filter = st.filter.as_str();
            // Pages showing at least one result (remembered here to avoid
            // walking the tiles again afterwards).
            let mut hit_pages: Vec<Uid> = Vec::new();
            // Shows the tiles of a block that match the filter; `true`
            // if at least one stays visible.
            let mut show_matching = |s: &Section| -> bool {
                let mut any = false;
                for (name_lower, child) in &s.children {
                    let matched = filter.is_empty() || name_lower.contains(filter);
                    child.set_visible(matched);
                    any = any || matched;
                }
                if any && !hit_pages.contains(&s.page) {
                    hit_pages.push(s.page);
                }
                any
            };

            if let Some(freq) = &st.frequents_ui {
                let any = show_matching(freq);
                freq.outer.set_visible(filter.is_empty() || any);
            }
            for ui in &st.folders_ui {
                let any = show_matching(&ui.section);
                if !filter.is_empty() {
                    ui.revealer.set_reveal_child(any);
                    ui.section.outer.set_visible(any);
                } else {
                    ui.section.outer.set_visible(true);
                    let collapsed = st
                        .layout
                        .page(ui.section.page)
                        .and_then(|p| p.folders.iter().find(|f| f.uid == ui.folder))
                        .map(|f| f.collapsed)
                        .unwrap_or(false);
                    ui.revealer.set_reveal_child(!collapsed);
                }
            }
            // Nothing matches: a message in place of the pages.
            let nothing = !filter.is_empty() && hit_pages.is_empty();
            self.stack.set_visible(!nothing);
            self.empty.set_visible(nothing);
            if nothing {
                self.empty_title.set_text(&tf(
                    "Nothing for “{q}”",
                    &[("q", self.search.text().trim())],
                ));
            }
            self.page_to_show(&st, &hit_pages)
        };
        if let Some(index) = jump {
            self.show_page(index);
        }
    }

    /// Index of the page to show in order to display the search results:
    /// `None` if the current page already has some (or if there are none
    /// anywhere), otherwise the first (leftmost) page that has some. Without this, a
    /// search started from page 2 would show nothing of an app filed on
    /// page 1.
    fn page_to_show(&self, st: &State, hit_pages: &[Uid]) -> Option<u32> {
        if st.filter.is_empty() {
            return None;
        }
        pick_page(self.current_page_uid(), hit_pages, |uid| {
            st.layout.page_index(uid)
        })
        .map(|i| i as u32)
    }

    pub(super) fn on_search_activate(self: &Rc<Self>) {
        let target = {
            let st = self.st.borrow();
            if st.filter.is_empty() {
                return;
            }
            let current = self.current_page_uid();
            let hit = |t: &&TileRef| t.child.is_visible() && t.name_lower.contains(&st.filter);
            st.tiles
                .iter()
                .find(|t| Some(t.page) == current && hit(t))
                .or_else(|| st.tiles.iter().find(hit))
                .map(|t| t.app_id.clone())
        };
        if let Some(id) = target {
            self.maybe_launch(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_stays_on_a_page_that_already_has_results() {
        let idx = |u: Uid| Some(u as usize);
        assert_eq!(pick_page(Some(2), &[3, 2], idx), None);
    }

    #[test]
    fn search_jumps_to_the_leftmost_page_with_results() {
        let idx = |u: Uid| Some(u as usize);
        assert_eq!(pick_page(Some(0), &[3, 1, 2], idx), Some(1));
        assert_eq!(pick_page(None, &[2], idx), Some(2));
    }

    #[test]
    fn search_without_results_does_not_move() {
        assert_eq!(pick_page(Some(0), &[], |u| Some(u as usize)), None);
    }
}
