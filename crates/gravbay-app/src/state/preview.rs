//! Preview & in-app editor state, file classification, and size guards.

use std::path::PathBuf;

use gravbay_core::RemoteEntry;
use sha2::{Digest, Sha256};

/// Maximum byte size allowed for read-only text preview (2 MB).
pub const MAX_TEXT_PREVIEW_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum byte size allowed for in-app text editing (1 MB).
pub const MAX_TEXT_EDIT_BYTES: u64 = 1024 * 1024;
/// Maximum byte size allowed for image preview (10 MB).
pub const MAX_IMAGE_PREVIEW_BYTES: u64 = 10 * 1024 * 1024;
/// Maximum byte size allowed for converted document/media preview (20 MB).
pub const MAX_DOC_PREVIEW_BYTES: u64 = 20 * 1024 * 1024;

/// Document conversion strategy used by `preview_convert`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentMode {
    /// Render PDF pages with `pdftoppm` (or macOS Quick Look fallback).
    Pdf,
    /// Extract readable text with macOS `textutil` (or Quick Look fallback).
    TextExtract,
    /// Generate a poster thumbnail via macOS Quick Look.
    Thumbnail,
}

/// Classified preview mode for a remote file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Text,
    Image,
    Archive,
    Document(DocumentMode),
    Binary,
    TooLarge { limit_bytes: u64 },
}

/// Loaded content displayed inside the right-hand preview/editor panel.
#[derive(Debug, Clone)]
pub enum PreviewContent {
    Loading,
    Text {
        language: &'static str,
        baseline_hash: [u8; 32],
        editable: bool,
    },
    Image {
        temp_path: PathBuf,
        bytes_len: u64,
        pdf_page: Option<usize>,
        source_path: Option<PathBuf>,
    },
    Binary {
        reason: &'static str,
    },
    TooLarge {
        size_bytes: u64,
        limit_bytes: u64,
    },
    Error(String),
}

/// Active state for the in-app preview & editor panel.
#[derive(Debug, Clone)]
pub struct PreviewState {
    pub entry: RemoteEntry,
    pub content: PreviewContent,
    pub temp_dir: Option<PathBuf>,
    pub editing: bool,
    pub saving: bool,
    pub expanded: bool,
    pub dirty: bool,
    pub revision: u64,
}

impl PreviewState {
    /// Create a loading preview state for `entry`.
    pub fn loading(entry: RemoteEntry, revision: u64) -> Self {
        Self {
            entry,
            content: PreviewContent::Loading,
            temp_dir: None,
            editing: false,
            saving: false,
            expanded: false,
            dirty: false,
            revision,
        }
    }

    pub fn is_text_editable(&self) -> bool {
        matches!(self.content, PreviewContent::Text { editable: true, .. })
    }
}

/// Compute SHA-256 hash of UTF-8 text content for dirty tracking.
pub fn content_hash(text: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.finalize().into()
}

/// Classify a file by name and size before downloading bytes.
pub fn classify_preview_kind(file_name: &str, size: Option<u64>) -> PreviewKind {
    let lower = file_name.to_lowercase();
    if is_image_name(&lower) {
        if let Some(sz) = size {
            if sz > MAX_IMAGE_PREVIEW_BYTES {
                return PreviewKind::TooLarge {
                    limit_bytes: MAX_IMAGE_PREVIEW_BYTES,
                };
            }
        }
        return PreviewKind::Image;
    }
    if let Some(mode) = detect_document_mode(&lower) {
        if let Some(sz) = size {
            if sz > MAX_DOC_PREVIEW_BYTES {
                return PreviewKind::TooLarge {
                    limit_bytes: MAX_DOC_PREVIEW_BYTES,
                };
            }
        }
        return PreviewKind::Document(mode);
    }
    if is_archive_name(&lower) {
        if let Some(sz) = size {
            if sz > MAX_DOC_PREVIEW_BYTES {
                return PreviewKind::TooLarge {
                    limit_bytes: MAX_DOC_PREVIEW_BYTES,
                };
            }
        }
        return PreviewKind::Archive;
    }
    if is_known_binary_name(&lower) {
        return PreviewKind::Binary;
    }
    if let Some(sz) = size {
        if sz > MAX_TEXT_PREVIEW_BYTES {
            return PreviewKind::TooLarge {
                limit_bytes: MAX_TEXT_PREVIEW_BYTES,
            };
        }
    }
    PreviewKind::Text
}

/// Return `true` when downloaded bytes are valid UTF-8 with no NUL control bytes.
pub fn is_probably_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

/// Map filename/extension to a `syntect` language identifier used by `EditorState`.
pub fn detect_syntax_language(file_name: &str) -> &'static str {
    let lower = file_name.to_lowercase();
    match lower.as_str() {
        "dockerfile" | "containerfile" => return "dockerfile",
        "makefile" | "gnumakefile" => return "makefile",
        ".gitignore" | ".env" | ".editorconfig" => return "ini",
        _ => {}
    }
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "rs" => "rust",
        "toml" => "toml",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "jsx" => "jsx",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" | "sass" => "scss",
        "xml" | "svg" => "xml",
        "py" | "pyi" => "python",
        "go" => "go",
        "sh" | "bash" | "zsh" => "bash",
        "sql" => "sql",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "java" => "java",
        "rb" => "ruby",
        "php" => "php",
        "ini" | "conf" | "cfg" | "env" => "ini",
        "diff" | "patch" => "diff",
        _ => "plaintext",
    }
}

fn is_image_name(lower: &str) -> bool {
    let ext = lower.rsplit('.').next().unwrap_or("");
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "tif" | "tiff" | "avif" | "ico"
    )
}

fn detect_document_mode(lower: &str) -> Option<DocumentMode> {
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "pdf" => Some(DocumentMode::Pdf),
        "doc" | "docx" | "rtf" | "odt" => Some(DocumentMode::TextExtract),
        "xls" | "xlsx" | "ppt" | "pptx" | "pages" | "numbers" | "key" | "heic" | "mp4" | "mov"
        | "webm" => Some(DocumentMode::Thumbnail),
        _ => None,
    }
}

fn is_archive_name(lower: &str) -> bool {
    lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".tar")
        || lower.ends_with(".gz")
}

fn is_known_binary_name(lower: &str) -> bool {
    let ext = lower.rsplit('.').next().unwrap_or("");
    matches!(
        ext,
        "zip"
            | "tar"
            | "gz"
            | "tgz"
            | "bz2"
            | "xz"
            | "7z"
            | "rar"
            | "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "mp3"
            | "wav"
            | "flac"
            | "ogg"
            | "mp4"
            | "mov"
            | "mkv"
            | "avi"
            | "webm"
            | "exe"
            | "dll"
            | "so"
            | "dylib"
            | "dmg"
            | "iso"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "ico"
            | "icns"
            | "bin"
            | "db"
            | "sqlite"
            | "sqlite3"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_text_image_binary_and_limits() {
        assert_eq!(
            classify_preview_kind("config.toml", Some(128)),
            PreviewKind::Text
        );
        assert_eq!(
            classify_preview_kind("photo.PNG", Some(50_000)),
            PreviewKind::Image
        );
        assert_eq!(
            classify_preview_kind("banner.gif", Some(1_800_000)),
            PreviewKind::Image
        );
        assert_eq!(
            classify_preview_kind("deck.pdf", Some(2_000_000)),
            PreviewKind::Document(DocumentMode::Pdf)
        );
        assert_eq!(
            classify_preview_kind("notes.docx", Some(50_000)),
            PreviewKind::Document(DocumentMode::TextExtract)
        );
        assert_eq!(
            classify_preview_kind("sheet.xlsx", Some(80_000)),
            PreviewKind::Document(DocumentMode::Thumbnail)
        );
        assert_eq!(
            classify_preview_kind("archive.tar.gz", Some(100)),
            PreviewKind::Archive
        );
        assert_eq!(
            classify_preview_kind("archive.zip", Some(100)),
            PreviewKind::Binary
        );
        assert_eq!(
            classify_preview_kind("huge.log", Some(MAX_TEXT_PREVIEW_BYTES + 1)),
            PreviewKind::TooLarge {
                limit_bytes: MAX_TEXT_PREVIEW_BYTES
            }
        );
        assert_eq!(
            classify_preview_kind("raw.png", Some(MAX_IMAGE_PREVIEW_BYTES + 1)),
            PreviewKind::TooLarge {
                limit_bytes: MAX_IMAGE_PREVIEW_BYTES
            }
        );
    }

    #[test]
    fn detects_languages_and_binary_bytes() {
        assert_eq!(detect_syntax_language("main.rs"), "rust");
        assert_eq!(detect_syntax_language("Dockerfile"), "dockerfile");
        assert_eq!(detect_syntax_language("docker-compose.yml"), "yaml");
        assert_eq!(detect_syntax_language("notes.unknown"), "plaintext");
        assert!(is_probably_text(b"hello world\n"));
        assert!(!is_probably_text(b"hello\0world"));
        assert!(!is_probably_text(&[0xFF, 0xFE, 0xFD]));
    }
}
