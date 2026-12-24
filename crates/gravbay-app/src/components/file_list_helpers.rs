//! Column visibility, type labels, and timestamp formatting helpers for `file_list`.

use gravbay_core::{EntryKind, RemoteEntry};

pub(crate) const COL_MODIFIED: f32 = 152.0;
pub(crate) const COL_TYPE: f32 = 104.0;
pub(crate) const COL_PERMS: f32 = 88.0;
pub(crate) const COL_SIZE: f32 = 84.0;
pub(crate) const COL_GAP: f32 = 12.0;

/// Responsive column visibility so narrow panes never collide headers or clip sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ColumnVisibility {
    pub show_type: bool,
    pub show_perms: bool,
}

impl ColumnVisibility {
    pub(crate) fn for_preview(preview_open: bool, preview_expanded: bool) -> Self {
        Self {
            show_type: !(preview_open && preview_expanded),
            show_perms: !preview_open,
        }
    }
}

/// Human-readable type description derived from entry kind and extension.
pub(crate) fn entry_type_label(entry: &RemoteEntry) -> String {
    match entry.kind {
        EntryKind::Directory => return "File folder".to_string(),
        EntryKind::Symlink => return "Symlink".to_string(),
        EntryKind::File => {}
    }
    match entry.name.rsplit_once('.').map(|(_, e)| e.to_lowercase()) {
        Some(ext) if ext == "pdf" => "PDF Document".to_string(),
        Some(ext) if ext == "md" => "MD File".to_string(),
        Some(ext) if !ext.is_empty() && ext.len() <= 6 => format!("{} File", ext.to_uppercase()),
        _ => "File".to_string(),
    }
}

/// Format timestamps in readable local form, e.g. `1 Nov 2024, 14:51`.
pub(crate) fn format_modified(dt: chrono::DateTime<chrono::Utc>) -> String {
    let local = dt.with_timezone(&chrono::Local);
    format!("{} {}", local.format("%-d %b %Y,"), local.format("%H:%M"))
}

/// Full local timestamp string shown inside tooltips on hover.
pub(crate) fn format_modified_full(dt: chrono::DateTime<chrono::Utc>) -> String {
    let local = dt.with_timezone(&chrono::Local);
    local.format("%A, %-d %B %Y %H:%M:%S %:z").to_string()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use gravbay_core::{EntryKind, RemoteEntry, RemotePath};

    use super::{entry_type_label, format_modified, ColumnVisibility};

    fn sample(name: &str, kind: EntryKind) -> RemoteEntry {
        RemoteEntry {
            path: RemotePath::root().join(name).expect("path"),
            name: name.to_string(),
            kind,
            size: None,
            modified: None,
            permissions: None,
            owner: None,
        }
    }

    #[test]
    fn hides_secondary_columns_when_preview_narrows_pane() {
        let wide = ColumnVisibility::for_preview(false, false);
        assert!(wide.show_type && wide.show_perms);

        let split = ColumnVisibility::for_preview(true, false);
        assert!(split.show_type && !split.show_perms);

        let expanded = ColumnVisibility::for_preview(true, true);
        assert!(!expanded.show_type && !expanded.show_perms);
    }

    #[test]
    fn labels_common_entry_types() {
        assert_eq!(
            entry_type_label(&sample("projects", EntryKind::Directory)),
            "File folder"
        );
        assert_eq!(
            entry_type_label(&sample("pitch.pdf", EntryKind::File)),
            "PDF Document"
        );
        assert_eq!(
            entry_type_label(&sample("budget.xlsx", EntryKind::File)),
            "XLSX File"
        );
        assert_eq!(
            entry_type_label(&sample("Makefile", EntryKind::File)),
            "File"
        );
    }

    #[test]
    fn formats_modified_as_readable_month_name() {
        let dt = chrono::Utc
            .with_ymd_and_hms(2024, 11, 1, 7, 51, 0)
            .single()
            .expect("valid datetime");
        let formatted = format_modified(dt);
        assert!(
            formatted.contains("Nov"),
            "expected month name: {formatted}"
        );
        assert!(
            formatted.contains("2024,"),
            "expected comma after year: {formatted}"
        );
        assert!(
            !formatted.contains('.'),
            "should not use dot-numeric format: {formatted}"
        );
    }
}
