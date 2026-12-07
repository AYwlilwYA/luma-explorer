//! Platform-independent fuzzy application launcher state machine (`Alt + Space`).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub path: String,
    pub folder: Option<String>,
    pub sort_bucket: Option<&'static str>,
    lower_name: String,
}

impl AppEntry {
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        let name = name.into();
        let lower_name = name.to_lowercase();
        Self {
            name,
            path: path.into(),
            folder: None,
            sort_bucket: None,
            lower_name,
        }
    }

    pub fn with_folder_and_bucket(
        name: impl Into<String>,
        path: impl Into<String>,
        folder: Option<String>,
        sort_bucket: Option<&'static str>,
    ) -> Self {
        let name = name.into();
        let lower_name = name.to_lowercase();
        Self {
            name,
            path: path.into(),
            folder,
            sort_bucket,
            lower_name,
        }
    }
}

#[derive(Debug, Default)]
pub struct LauncherState {
    pub visible: bool,
    pub query: String,
    pub selected: usize,
    entries: Vec<AppEntry>,
    filtered: Vec<usize>,
}

impl LauncherState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_entries(&mut self, mut entries: Vec<AppEntry>) {
        entries.sort_by(|a, b| a.lower_name.cmp(&b.lower_name));
        entries.dedup_by(|a, b| a.lower_name == b.lower_name);
        self.entries = entries;
        self.recompute_filter();
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn open(&mut self) {
        self.visible = true;
        self.query.clear();
        self.selected = 0;
        self.recompute_filter();
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.query.clear();
        self.selected = 0;
    }

    pub fn push_char(&mut self, ch: char) {
        if !ch.is_control() && self.query.chars().count() < 64 {
            self.query.push(ch);
            self.selected = 0;
            self.recompute_filter();
        }
    }

    pub fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.selected = 0;
            self.recompute_filter();
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.filtered.len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = (self.selected as isize + delta).rem_euclid(len as isize);
        self.selected = next as usize;
    }

    pub fn selected_entry(&self) -> Option<&AppEntry> {
        let idx = *self.filtered.get(self.selected)?;
        self.entries.get(idx)
    }

    pub fn visible_results(&self, max_rows: usize) -> Vec<(&AppEntry, bool)> {
        self.filtered
            .iter()
            .take(max_rows)
            .enumerate()
            .filter_map(|(row, &idx)| {
                self.entries
                    .get(idx)
                    .map(|e| (e, row == self.selected))
            })
            .collect()
    }

    fn recompute_filter(&mut self) {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            self.filtered = (0..self.entries.len()).collect();
            return;
        }
        let mut scored: Vec<(i32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| fuzzy_score(&e.lower_name, &q).map(|s| (s, idx)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        self.filtered = scored.into_iter().map(|(_, idx)| idx).collect();
        if self.selected >= self.filtered.len() {
            self.selected = 0;
        }
    }
}

/// Simple deterministic fuzzy matcher: prefix > substring > ordered subsequence.
fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
    if haystack == needle {
        return Some(1000);
    }
    if haystack.starts_with(needle) {
        return Some(800 - (haystack.len().min(200) as i32));
    }
    if let Some(pos) = haystack.find(needle) {
        return Some(500 - (pos.min(200) as i32));
    }
    // Ordered subsequence match (e.g., "vsc" -> "visual studio code")
    let mut h_chars = haystack.chars();
    let mut matched = 0i32;
    for nc in needle.chars() {
        let mut found = false;
        for hc in h_chars.by_ref() {
            if hc == nc {
                found = true;
                matched += 10;
                break;
            }
        }
        if !found {
            return None;
        }
    }
    Some(100 + matched - (haystack.len().min(100) as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_fuzzy_ranking_and_navigation() {
        let mut l = LauncherState::new();
        l.set_entries(vec![
            AppEntry::new("Microsoft Edge", "edge.lnk"),
            AppEntry::new("Visual Studio Code", "code.lnk"),
            AppEntry::new("Notepad", "notepad.lnk"),
            AppEntry::new("记事本", "notepad_cn.lnk"),
        ]);
        l.open();
        assert_eq!(l.entry_count(), 4);

        // Subsequence match "vsc" -> Visual Studio Code
        for c in "vsc".chars() {
            l.push_char(c);
        }
        assert_eq!(l.selected_entry().unwrap().name, "Visual Studio Code");

        // Backspace back to empty, test Chinese query
        l.backspace();
        l.backspace();
        l.backspace();
        l.push_char('记');
        assert_eq!(l.selected_entry().unwrap().name, "记事本");

        // Wrap-around navigation
        l.close();
        l.open();
        l.move_selection(-1);
        assert_eq!(l.selected, 3);
        l.move_selection(1);
        assert_eq!(l.selected, 0);
    }
}
