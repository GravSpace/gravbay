//! Open the active SFTP connection in the system Terminal emulator (`F12`).

use std::process::Command;

use gpui_kit::Context;
use gravbay_core::{AuthMethod, Bookmark, ProtocolKind};

use crate::app::GravbayApp;
use crate::state::Toast;

/// Format a safe, shell-ready `ssh` command string for a bookmark, optional `ProxyJump` hop chain (outermost first), and remote directory.
pub(crate) fn format_ssh_command(
    bm: &Bookmark,
    jump_chain: &[&Bookmark],
    remote_dir: Option<&str>,
) -> String {
    let user = if bm.username.trim().is_empty() {
        String::new()
    } else {
        format!("{}@", bm.username.trim())
    };
    let mut cmd = format!("ssh -p {} {}{}", bm.port, user, bm.host.trim());
    if !jump_chain.is_empty() {
        let hops: Vec<String> = jump_chain
            .iter()
            .map(|jb| {
                let juser = if jb.username.trim().is_empty() {
                    String::new()
                } else {
                    format!("{}@", jb.username.trim())
                };
                if jb.port == 22 {
                    format!("{juser}{}", jb.host.trim())
                } else {
                    format!("{juser}{}:{}", jb.host.trim(), jb.port)
                }
            })
            .collect();
        cmd.push_str(&format!(" -J {}", shell_quote(&hops.join(","))));
    }
    if let AuthMethod::SshKey { key_path } = &bm.auth {
        let kp = key_path.display().to_string();
        if !kp.trim().is_empty() {
            cmd.push_str(&format!(" -i {}", shell_quote(&kp)));
        }
    }
    if let Some(dir) = remote_dir.map(str::trim).filter(|d| !d.is_empty() && *d != "/") {
        cmd.push_str(&format!(" -t {}", shell_quote(&format!("cd {} && exec $SHELL -l", shell_quote(dir)))));
    }
    cmd
}

fn shell_quote(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "'\\''"))
}

fn launch_system_terminal(ssh_cmd: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let escaped = ssh_cmd.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("tell application \"Terminal\" to do script \"{escaped}\"\ntell application \"Terminal\" to activate");
        Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let status = Command::new("cmd")
            .args(["/C", "start", "cmd", "/K", ssh_cmd])
            .spawn();
        status.map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("sh")
            .args(["-c", &format!("x-terminal-emulator -e sh -lc {} || gnome-terminal -- sh -lc {}", shell_quote(ssh_cmd), shell_quote(ssh_cmd))])
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

impl GravbayApp {
    /// Launch the OS terminal running `ssh` to the active tab's SFTP host.
    pub(crate) fn open_ssh_terminal_active(&mut self, cx: &mut Context<Self>) {
        let tab = self.tabs.active();
        let Some(bm) = tab.bookmark.as_ref() else {
            return;
        };
        if bm.protocol != ProtocolKind::Sftp {
            self.show_toast(Toast::info("SSH Terminal is only available for SFTP tabs"));
            cx.notify();
            return;
        }
        let jump_chain = match crate::app_pools_connect::resolve_jump_chain(
            bm,
            &self.bookmarks.config.bookmarks,
        ) {
            Ok(c) => c,
            Err(err) => {
                self.show_toast(Toast::error(err.to_string()));
                cx.notify();
                return;
            }
        };
        let dir = tab.browser.current_path.as_str();
        let cmd = format_ssh_command(bm, &jump_chain, Some(dir));
        match launch_system_terminal(&cmd) {
            Ok(()) => self.show_toast(Toast::success(format!("Opened SSH terminal for {}", bm.name))),
            Err(err) => self.show_toast(Toast::error(format!("Could not launch terminal: {err}"))),
        }
        cx.notify();
    }

    /// Generate a 1-hour presigned share link and copy it directly to the clipboard (`F7`).
    pub(crate) fn copy_quick_share_link(&mut self, entry: gravbay_core::RemoteEntry, cx: &mut Context<Self>) {
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let path = entry.path.clone();
        let name = entry.name.clone();
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { fs.presign_get(&path, 3_600).await }).await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(Ok(url)) => {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url));
                        app.show_toast(Toast::success(format!("Copied 1h share link for {name}")));
                    }
                    Ok(Err(err)) => app.show_toast(Toast::error(err.to_string())),
                    Err(err) => app.show_toast(Toast::error(format!("Share link failed: {err}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn formats_ssh_command_with_key_and_dir() {
        let mut bm = Bookmark::new(
            "id",
            "Prod",
            ProtocolKind::Sftp,
            "example.com",
            "deploy",
            AuthMethod::SshKey {
                key_path: PathBuf::from("/tmp/id_ed25519"),
            },
        );
        bm.port = 2222;
        let cmd = format_ssh_command(&bm, &[], Some("/var/www"));
        assert!(cmd.starts_with("ssh -p 2222 deploy@example.com"));
        assert!(cmd.contains("-i '/tmp/id_ed25519'"));
        assert!(cmd.contains("/var/www"));
    }

    #[test]
    fn formats_ssh_command_with_proxy_jump() {
        let bm = Bookmark::new(
            "id",
            "Internal",
            ProtocolKind::Sftp,
            "10.0.0.10",
            "app",
            AuthMethod::Password,
        );
        let mut jump = Bookmark::new(
            "jump",
            "Bastion",
            ProtocolKind::Sftp,
            "bastion.example.com",
            "ops",
            AuthMethod::Password,
        );
        jump.port = 2202;
        let mut mid = Bookmark::new(
            "mid",
            "Hop1",
            ProtocolKind::Sftp,
            "10.0.0.2",
            "relay",
            AuthMethod::Password,
        );
        mid.port = 22;
        let cmd = format_ssh_command(&bm, &[&jump, &mid], None);
        assert!(cmd.contains("-J 'ops@bastion.example.com:2202,relay@10.0.0.2'"));
    }
}
