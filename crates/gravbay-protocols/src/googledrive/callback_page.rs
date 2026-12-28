//! Self-contained Material You HTML page returned on the local Google OAuth callback.

/// Render the OAuth loopback redirect page with zero external assets or JavaScript.
#[must_use]
pub fn render_callback_html_with_scope(
    ok: bool,
    error_code: Option<&str>,
    scope_label: &str,
) -> String {
    let title = if ok {
        "Google Drive connected — gravbay"
    } else {
        "Authorization failed — gravbay"
    };
    let (badge_class, icon_svg, heading, body_copy, detail_html, footer_copy) = if ok {
        (
            "status-ok",
            CHECK_ICON_SVG,
            "Google Drive connected",
            "Your account is linked and ready. You can safely close this browser tab and return to Gravbay.",
            format!(
                r#"<div class="meta" role="list">
        <div class="meta-row" role="listitem"><span>Access scope</span><strong>Google Drive ({})</strong></div>
        <div class="meta-row" role="listitem"><span>Redirect</span><strong>Local loopback verified</strong></div>
        <div class="meta-row" role="listitem"><span>Credentials</span><strong>Stored in OS keychain</strong></div>
      </div>"#,
                escape_html(scope_label)
            ),
            r#"Press <kbd>⌘W</kbd> or <kbd>Ctrl+W</kbd> to close this tab"#,
        )
    } else {
        let reason = friendly_error_reason(error_code);
        let code_row = error_code
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|c| {
                format!(
                    r#"<div class="meta-row" role="listitem"><span>Error code</span><code>{}</code></div>"#,
                    escape_html(c)
                )
            })
            .unwrap_or_default();
        (
            "status-err",
            ERROR_ICON_SVG,
            "Authorization failed",
            "Google Drive could not be connected. Return to Gravbay and try signing in again.",
            format!(
                r#"<div class="meta" role="list">
        <div class="meta-row" role="listitem"><span>Reason</span><strong>{}</strong></div>
        {code_row}
      </div>"#,
                escape_html(&reason)
            ),
            "No credentials were saved · safe to close this tab",
        )
    };

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="color-scheme" content="light dark">
  <title>{title}</title>
  <style>
{CALLBACK_CSS}
  </style>
</head>
<body>
  <main class="shell">
    <section class="card" role="status" aria-live="polite">
      <header class="brand-row">
        <span class="brand">
          {GRAVBAY_SYMBOL_SVG}
          <span class="wordmark">gravbay</span>
        </span>
        <span class="pill">OAuth 2.0</span>
      </header>
      <div class="hero">
        <div class="status-icon {badge_class}" aria-hidden="true">{icon_svg}</div>
        <div class="copy">
          <h1>{heading}</h1>
          <p>{body_copy}</p>
        </div>
      </div>
      {detail_html}
      <footer class="hint">{footer_copy}</footer>
    </section>
  </main>
</body>
</html>"#
    )
}

fn friendly_error_reason(code: Option<&str>) -> String {
    match code.map(str::trim).unwrap_or("") {
        "access_denied" => "Sign-in was canceled before access was granted.".to_string(),
        "state_mismatch" => "Security state check failed for this callback.".to_string(),
        "missing_code" => "Google did not return an authorization code.".to_string(),
        other if !other.is_empty() => format!("OAuth returned an unexpected error ({other})."),
        _ => "Authorization did not complete.".to_string(),
    }
}

/// Escape untrusted text before inserting into HTML content.
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

const GRAVBAY_SYMBOL_SVG: &str = r##"<svg width="24" height="24" viewBox="0 0 256 256" fill="none" aria-hidden="true">
  <path fill="currentColor" class="logo-bay" d="M 38 134 A 18 18 0 0 1 74 134 A 54 54 0 0 0 182 134 A 18 18 0 0 1 218 134 A 90 90 0 0 1 38 134 Z"/>
  <rect fill="#FFB020" x="116" y="34" width="24" height="50" rx="12"/>
  <circle fill="#FFB020" cx="128" cy="128" r="24"/>
</svg>"##;

const CHECK_ICON_SVG: &str = r#"<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"#;

const ERROR_ICON_SVG: &str = r#"<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 8v4.5"/><path d="M12 16h.01"/></svg>"#;

const CALLBACK_CSS: &str = r#"    :root {
      color-scheme: light dark;
      --bg: #EDF0F7;
      --card: #FBFBFF;
      --surface: #F0F2FA;
      --surface-high: #E6EAF4;
      --border: rgba(40, 48, 73, 0.13);
      --border-subtle: rgba(40, 48, 73, 0.08);
      --text: #181C27;
      --text-secondary: #454B5E;
      --text-muted: #6C7286;
      --primary: #3B5CCC;
      --primary-container: #DCE5FF;
      --on-primary-container: #1C2A4B;
      --ok-bg: #DDF5E8;
      --ok-fg: #16794B;
      --err-bg: #FFDAD6;
      --err-fg: #BA1A1A;
      --shadow: 0 18px 42px rgba(24, 28, 39, 0.08), 0 2px 8px rgba(24, 28, 39, 0.04);
    }
    @media (prefers-color-scheme: dark) {
      :root {
        --bg: #0F1117;
        --card: #161922;
        --surface: #202430;
        --surface-high: #262B38;
        --border: rgba(197, 200, 220, 0.14);
        --border-subtle: rgba(197, 200, 220, 0.08);
        --text: #E3E6F2;
        --text-secondary: #B3B8CA;
        --text-muted: #82889C;
        --primary: #ADC6FF;
        --primary-container: #303B57;
        --on-primary-container: #DAE2F9;
        --ok-bg: #153326;
        --ok-fg: #7DDCA5;
        --err-bg: #5C1D1A;
        --err-fg: #FFB4AB;
        --shadow: 0 22px 48px rgba(0, 0, 0, 0.42), 0 2px 10px rgba(0, 0, 0, 0.25);
      }
    }
    * { box-sizing: border-box; }
    html, body { height: 100%; margin: 0; }
    body {
      font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif;
      background: var(--bg);
      color: var(--text);
      -webkit-font-smoothing: antialiased;
    }
    .shell {
      min-height: 100%;
      display: grid;
      place-items: center;
      padding: 24px;
    }
    .card {
      width: 100%;
      max-width: 440px;
      background: var(--card);
      border: 1px solid var(--border);
      border-radius: 28px;
      padding: 28px;
      box-shadow: var(--shadow);
      display: flex;
      flex-direction: column;
      gap: 22px;
    }
    .brand-row {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
    }
    .brand { display: inline-flex; align-items: center; gap: 9px; color: var(--primary); }
    .wordmark {
      color: var(--text);
      font-size: 15px;
      font-weight: 600;
      letter-spacing: -0.01em;
    }
    .pill {
      padding: 4px 10px;
      border-radius: 999px;
      background: var(--primary-container);
      color: var(--on-primary-container);
      font-size: 11px;
      font-weight: 600;
      letter-spacing: 0.01em;
    }
    .hero { display: flex; flex-direction: column; gap: 14px; }
    .status-icon {
      width: 54px;
      height: 54px;
      border-radius: 18px;
      display: grid;
      place-items: center;
    }
    .status-ok { background: var(--ok-bg); color: var(--ok-fg); }
    .status-err { background: var(--err-bg); color: var(--err-fg); }
    .copy h1 {
      margin: 0 0 6px;
      font-size: 22px;
      line-height: 1.25;
      font-weight: 600;
      letter-spacing: -0.02em;
    }
    .copy p {
      margin: 0;
      color: var(--text-secondary);
      font-size: 14px;
      line-height: 1.5;
    }
    .meta {
      background: var(--surface);
      border: 1px solid var(--border-subtle);
      border-radius: 18px;
      padding: 14px 16px;
      display: flex;
      flex-direction: column;
      gap: 10px;
    }
    .meta-row {
      display: flex;
      align-items: baseline;
      justify-content: space-between;
      gap: 16px;
      font-size: 12.5px;
    }
    .meta-row span { color: var(--text-muted); flex-shrink: 0; }
    .meta-row strong {
      color: var(--text);
      font-weight: 500;
      text-align: right;
    }
    .meta-row code {
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 11.5px;
      color: var(--err-fg);
      background: var(--err-bg);
      padding: 2px 7px;
      border-radius: 6px;
      word-break: break-all;
    }
    .hint {
      padding-top: 2px;
      text-align: center;
      font-size: 12px;
      color: var(--text-muted);
    }
    kbd {
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 11px;
      padding: 2px 6px;
      border-radius: 6px;
      background: var(--surface-high);
      border: 1px solid var(--border-subtle);
      color: var(--text-secondary);
    }"#;
