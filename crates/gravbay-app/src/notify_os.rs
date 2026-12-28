//! Zero-dependency OS desktop notifications for background transfer/sync completion (`N4`).

use std::process::Command;

/// Send a native desktop notification when enabled (best-effort, non-blocking).
pub(crate) fn send_os_notification(title: &str, body: &str) {
    let title = sanitize(title);
    let body = sanitize(body);
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        {
            let script = format!(
                "display notification \"{}\" with title \"{}\"",
                escape_applescript(&body),
                escape_applescript(&title)
            );
            let _ = Command::new("osascript").args(["-e", &script]).status();
        }
        #[cfg(target_os = "linux")]
        {
            let _ = Command::new("notify-send").args([&title, &body]).status();
        }
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &format!(
                        "[void][System.Reflection.Assembly]::LoadWithPartialName('System.Windows.Forms');\
                         $n=New-Object System.Windows.Forms.NotifyIcon;\
                         $n.Icon=[System.Drawing.SystemIcons]::Information;\
                         $n.Visible=$true;\
                         $n.ShowBalloonTip(4000,'{}','{}','Info')",
                        title.replace('\'', "''"),
                        body.replace('\'', "''")
                    ),
                ])
                .status();
        }
    });
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect()
}

#[cfg(target_os = "macos")]
fn escape_applescript(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
