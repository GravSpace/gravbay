//! Filename conflict resolution helpers.

use std::collections::HashSet;

/// Generate a non-colliding filename by appending ` (n)` before the extension.
///
/// Example: `"index.html"` -> `"index (1).html"`.
#[must_use]
pub fn unique_renamed_path(file_name: &str, existing: &HashSet<String>) -> String {
    if !existing.contains(file_name) {
        return file_name.to_string();
    }
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (file_name, String::new()),
    };
    let mut counter: u32 = 1;
    loop {
        let candidate = format!("{stem} ({counter}){ext}");
        if !existing.contains(&candidate) {
            return candidate;
        }
        counter = counter.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::unique_renamed_path;

    #[test]
    fn appends_counter_before_extension() {
        let existing: HashSet<String> = ["report.pdf", "report (1).pdf"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            unique_renamed_path("report.pdf", &existing),
            "report (2).pdf"
        );
    }

    #[test]
    fn preserves_dotfiles_without_extension() {
        let existing: HashSet<String> = [".env"].into_iter().map(String::from).collect();
        assert_eq!(unique_renamed_path(".env", &existing), ".env (1)");
    }
}
