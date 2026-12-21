use std::collections::{HashMap, VecDeque};

use crate::UiElement;

fn is_visible(el: &UiElement) -> bool {
    !el.name.trim().is_empty() || el.control_type == "Edit"
}

/// Formats a single UIA element line using its 1-based `#ID` and exact click center `@cx,cy`.
pub fn format_element_line(id: usize, el: &UiElement) -> String {
    let cx = (el.bounds[0] + el.bounds[2]) / 2;
    let cy = (el.bounds[1] + el.bounds[3]) / 2;
    format!(
        "#{id} [{}] \"{}\" @{cx},{cy} {:?}{}",
        el.control_type,
        el.name,
        el.bounds,
        if el.is_enabled { "" } else { " (disabled)" }
    )
}

/// Computes a compact `+`/`-`/`~` delta between two UIA element snapshots.
///
/// Returns:
/// - `None` when `prev` has no visible elements or more than 60% of elements changed
///   (signaling the caller to send the full ranked element list instead).
/// - `Some("(no foreground UI changes since last step)")` when identical.
/// - `Some(delta)` listing added (`+`), modified (`~`), and removed (`-`) elements,
///   capped at `max_items` lines.
pub fn compute_uia_delta(
    prev: &[UiElement],
    curr: &[UiElement],
    max_items: usize,
) -> Option<String> {
    if prev.is_empty() {
        return None;
    }

    let prev_vis: Vec<(usize, &UiElement)> = prev
        .iter()
        .enumerate()
        .filter(|(_, e)| is_visible(e))
        .collect();
    if prev_vis.is_empty() {
        return None;
    }
    let curr_vis: Vec<(usize, &UiElement)> = curr
        .iter()
        .enumerate()
        .filter(|(_, e)| is_visible(e))
        .collect();

    let mut prev_by_idx: HashMap<usize, usize> = HashMap::with_capacity(prev_vis.len());
    for (pos, (idx, _)) in prev_vis.iter().enumerate() {
        prev_by_idx.insert(*idx, pos);
    }

    let mut prev_matched = vec![false; prev_vis.len()];
    let mut curr_matched = vec![false; curr_vis.len()];

    let mut modified: Vec<(usize, &UiElement)> = Vec::new();
    let mut added: Vec<(usize, &UiElement)> = Vec::new();
    let mut removed: Vec<&str> = Vec::new();

    // Pass 1: exact original index match with same (control_type, name).
    for (c_pos, (c_idx, c_el)) in curr_vis.iter().enumerate() {
        if let Some(&p_pos) = prev_by_idx.get(c_idx) {
            let (_, p_el) = prev_vis[p_pos];
            if p_el.control_type == c_el.control_type && p_el.name == c_el.name {
                prev_matched[p_pos] = true;
                curr_matched[c_pos] = true;
                if p_el.bounds != c_el.bounds || p_el.is_enabled != c_el.is_enabled {
                    modified.push((*c_idx + 1, c_el));
                }
            }
        }
    }

    // Pass 2: match remaining elements by (control_type, name).
    let mut unmatched_prev: HashMap<(&str, &str), VecDeque<usize>> = HashMap::new();
    for (p_pos, (_, p_el)) in prev_vis.iter().enumerate() {
        if !prev_matched[p_pos] {
            unmatched_prev
                .entry((p_el.control_type.as_str(), p_el.name.as_str()))
                .or_default()
                .push_back(p_pos);
        }
    }

    for (c_pos, (c_idx, c_el)) in curr_vis.iter().enumerate() {
        if curr_matched[c_pos] {
            continue;
        }
        let key = (c_el.control_type.as_str(), c_el.name.as_str());
        if let Some(p_pos) = unmatched_prev.get_mut(&key).and_then(VecDeque::pop_front) {
            prev_matched[p_pos] = true;
            curr_matched[c_pos] = true;
            let (_, p_el) = prev_vis[p_pos];
            if p_el.bounds != c_el.bounds || p_el.is_enabled != c_el.is_enabled {
                modified.push((*c_idx + 1, c_el));
            }
        } else {
            added.push((*c_idx + 1, c_el));
        }
    }

    for (p_pos, (_, p_el)) in prev_vis.iter().enumerate() {
        if !prev_matched[p_pos] {
            removed.push(p_el.name.as_str());
        }
    }

    let changed = added.len() + modified.len() + removed.len();
    if changed == 0 {
        return Some("(no foreground UI changes since last step)".into());
    }

    let total = prev_vis.len().max(curr_vis.len());
    if changed * 100 > total * 60 {
        return None;
    }

    let mut lines = Vec::with_capacity(changed.min(max_items) + 1);
    let mut omitted = 0usize;
    for (id, el) in added {
        if lines.len() < max_items {
            lines.push(format!("+ {}", format_element_line(id, el)));
        } else {
            omitted += 1;
        }
    }
    for (id, el) in modified {
        if lines.len() < max_items {
            lines.push(format!("~ {}", format_element_line(id, el)));
        } else {
            omitted += 1;
        }
    }
    for name in removed {
        if lines.len() < max_items {
            lines.push(format!("- \"{name}\""));
        } else {
            omitted += 1;
        }
    }
    if omitted > 0 {
        lines.push(format!("(... {omitted} more changes omitted)"));
    }

    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(control_type: &str, name: &str, bounds: [i32; 4], is_enabled: bool) -> UiElement {
        UiElement {
            name: name.to_string(),
            control_type: control_type.to_string(),
            bounds,
            is_enabled,
            is_password: false,
        }
    }

    #[test]
    fn format_element_line_includes_exact_center_coords() {
        let b = el("Button", "Play", [800, 390, 840, 430], true);
        let line = format_element_line(24, &b);
        assert_eq!(line, "#24 [Button] \"Play\" @820,410 [800, 390, 840, 430]");
    }

    #[test]
    fn empty_prev_returns_none() {
        let curr = vec![el("Button", "Save", [0, 0, 80, 30], true)];
        assert_eq!(compute_uia_delta(&[], &curr, 64), None);
    }

    #[test]
    fn identical_snapshots_return_no_changes() {
        let snap = vec![
            el("Button", "OK", [10, 10, 60, 40], true),
            el("Button", "Cancel", [70, 10, 130, 40], true),
            el("Edit", "", [10, 60, 200, 90], true),
        ];
        assert_eq!(
            compute_uia_delta(&snap, &snap, 64),
            Some("(no foreground UI changes since last step)".into())
        );
    }

    #[test]
    fn single_element_addition_and_move() {
        let prev = vec![
            el("Button", "Back", [0, 0, 40, 30], true),
            el("Button", "Forward", [45, 0, 85, 30], true),
            el("Button", "Reload", [90, 0, 130, 30], true),
            el("Button", "Home", [135, 0, 175, 30], true),
        ];
        let mut curr = prev.clone();
        curr[1].bounds = [50, 0, 90, 30];
        curr.push(el("Link", "Docs", [20, 200, 100, 220], true));

        let delta = compute_uia_delta(&prev, &curr, 64).expect("expected delta");
        assert!(delta.contains("+ #5 [Link] \"Docs\" @60,210 [20, 200, 100, 220]"));
        assert!(delta.contains("~ #2 [Button] \"Forward\" @70,15 [50, 0, 90, 30]"));
        assert!(!delta.contains("Back"));
        assert!(!delta.contains("Reload"));
        assert!(!delta.contains("Home"));
    }

    #[test]
    fn single_element_removed_emits_minus_line() {
        let prev = vec![
            el("Button", "One", [0, 0, 40, 30], true),
            el("Button", "Two", [45, 0, 85, 30], true),
            el("Button", "Three", [90, 0, 130, 30], true),
            el("Button", "Four", [135, 0, 175, 30], true),
        ];
        let curr = vec![prev[0].clone(), prev[2].clone(), prev[3].clone()];

        let delta = compute_uia_delta(&prev, &curr, 64).expect("expected delta");
        assert!(delta.contains("- \"Two\""));
        assert!(!delta.contains("One"));
        assert!(!delta.contains("Three"));
    }

    #[test]
    fn large_change_falls_back_to_none() {
        let prev = vec![
            el("Button", "A", [0, 0, 40, 30], true),
            el("Button", "B", [45, 0, 85, 30], true),
            el("Button", "C", [90, 0, 130, 30], true),
            el("Button", "D", [135, 0, 175, 30], true),
            el("Button", "E", [180, 0, 220, 30], true),
        ];
        let curr = vec![
            el("Button", "A", [0, 0, 40, 30], true),
            el("Button", "X", [45, 0, 85, 30], true),
            el("Button", "Y", [90, 0, 130, 30], true),
            el("Button", "Z", [135, 0, 175, 30], true),
            el("Button", "W", [180, 0, 220, 30], true),
        ];
        assert_eq!(compute_uia_delta(&prev, &curr, 64), None);
    }

    #[test]
    fn respects_max_items_limit() {
        let prev = vec![
            el("Button", "One", [0, 0, 40, 30], true),
            el("Button", "Two", [45, 0, 85, 30], true),
            el("Button", "Three", [90, 0, 130, 30], true),
            el("Button", "Four", [135, 0, 175, 30], true),
            el("Button", "Five", [180, 0, 220, 30], true),
        ];
        let mut curr = prev.clone();
        curr.push(el("Link", "New1", [10, 200, 50, 220], true));
        curr.push(el("Link", "New2", [60, 200, 100, 220], true));

        let delta = compute_uia_delta(&prev, &curr, 1).expect("expected delta");
        assert!(delta.contains("+ #6 [Link] \"New1\""));
        assert!(delta.contains("(... 1 more changes omitted)"));
    }
}
