//! Safe OS-backed preview conversion for PDF, Office documents, and media thumbnails.
//!
//! Uses `Command::arg` exclusively (no shell interpolation) and bounded timeouts so
//! corrupt files cannot hang background workers or the UI thread.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

const CONVERT_TIMEOUT: Duration = Duration::from_secs(12);

/// Result of converting a downloaded document/media file for in-app preview.
#[derive(Debug, Clone)]
pub enum ConvertedPreview {
    /// Extracted UTF-8 text (e.g. from `.doc`, `.docx`, `.rtf`, `.odt`).
    Text(String),
    /// Rendered PNG preview image (with optional page metadata for PDFs).
    Image {
        png_path: PathBuf,
        page: Option<usize>,
        source_path: PathBuf,
    },
    /// No local converter succeeded; display a clean explanation + external-open action.
    Unavailable(&'static str),
}

/// Convert a PDF page (1-indexed) to a PNG file using `pdftoppm` or macOS Quick Look.
pub async fn convert_pdf_page(source: &Path, out_dir: &Path, page: usize) -> ConvertedPreview {
    if let Some(png) = run_pdftoppm(source, out_dir, page).await {
        return ConvertedPreview::Image {
            png_path: png,
            page: Some(page),
            source_path: source.to_path_buf(),
        };
    }
    if cfg!(target_os = "macos") {
        if let Some(png) = run_qlmanage(source, out_dir).await {
            return ConvertedPreview::Image {
                png_path: png,
                page: None,
                source_path: source.to_path_buf(),
            };
        }
    }
    ConvertedPreview::Unavailable(
        "Install Poppler (pdftoppm) or use Open externally to view this PDF.",
    )
}

/// Convert Office/RTF documents to read-only text (macOS `textutil`), falling back to Quick Look.
pub async fn convert_office_document(source: &Path, out_dir: &Path) -> ConvertedPreview {
    if cfg!(target_os = "macos") {
        if let Some(text) = run_textutil(source).await {
            return ConvertedPreview::Text(text);
        }
        if let Some(png) = run_qlmanage(source, out_dir).await {
            return ConvertedPreview::Image {
                png_path: png,
                page: None,
                source_path: source.to_path_buf(),
            };
        }
    }
    ConvertedPreview::Unavailable(
        "In-app document preview uses macOS textutil/Quick Look. Download or open externally.",
    )
}

/// Render a high-resolution poster thumbnail for spreadsheets, slides, HEIC, or video.
pub async fn convert_thumbnail(source: &Path, out_dir: &Path) -> ConvertedPreview {
    if cfg!(target_os = "macos") {
        if let Some(png) = run_qlmanage(source, out_dir).await {
            return ConvertedPreview::Image {
                png_path: png,
                page: None,
                source_path: source.to_path_buf(),
            };
        }
    }
    ConvertedPreview::Unavailable(
        "In-app thumbnail preview is available on macOS via Quick Look. Download or open externally.",
    )
}

async fn run_pdftoppm(source: &Path, out_dir: &Path, page: usize) -> Option<PathBuf> {
    let prefix = out_dir.join(format!("pdf-page-{page}"));
    let page_str = page.max(1).to_string();
    let mut cmd = Command::new("pdftoppm");
    cmd.arg("-png")
        .arg("-r")
        .arg("144")
        .arg("-singlefile")
        .arg("-f")
        .arg(&page_str)
        .arg("-l")
        .arg(&page_str)
        .arg(source)
        .arg(&prefix)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let status = tokio::time::timeout(CONVERT_TIMEOUT, cmd.status())
        .await
        .ok()?
        .ok()?;
    if !status.success() {
        return None;
    }
    let out = prefix.with_extension("png");
    out.exists().then_some(out)
}

async fn run_textutil(source: &Path) -> Option<String> {
    let mut cmd = Command::new("textutil");
    cmd.arg("-convert")
        .arg("txt")
        .arg("-stdout")
        .arg(source)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(CONVERT_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (!text.trim().is_empty()).then_some(text)
}

async fn run_qlmanage(source: &Path, out_dir: &Path) -> Option<PathBuf> {
    let mut cmd = Command::new("qlmanage");
    cmd.arg("-t")
        .arg("-s")
        .arg("1200")
        .arg("-o")
        .arg(out_dir)
        .arg(source)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let status = tokio::time::timeout(CONVERT_TIMEOUT, cmd.status())
        .await
        .ok()?
        .ok()?;
    if !status.success() {
        return None;
    }
    let file_name = source.file_name()?.to_string_lossy();
    let candidate = out_dir.join(format!("{file_name}.png"));
    candidate.exists().then_some(candidate)
}

/// Probe whether a specific PDF page can be rendered, used for Next page checks.
pub fn temp_preview_dir(seq: u64) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir()
        .join(format!("gravbay-preview-{}", std::process::id()))
        .join(seq.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Replace unsafe filename characters while preserving extensions for OS converters.
pub fn sanitize_preview_name(file_name: &str) -> String {
    file_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Write raw downloaded bytes into a per-preview temp directory.
pub fn write_preview_file(
    seq: u64,
    file_name: &str,
    bytes: &[u8],
) -> Result<(PathBuf, PathBuf), String> {
    let dir = temp_preview_dir(seq)?;
    let path = dir.join(sanitize_preview_name(file_name));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok((dir, path))
}
