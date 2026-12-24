//! Lightweight `~/.ssh/config` parser for bookmark import.

use std::path::PathBuf;

/// One concrete `Host` entry extracted from an OpenSSH config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHostEntry {
    /// Host alias from the `Host` directive.
    pub alias: String,
    /// Resolved `HostName` (defaults to `alias` when omitted).
    pub hostname: String,
    /// Optional `User`.
    pub user: Option<String>,
    /// Port (defaults to 22).
    pub port: u16,
    /// Optional `IdentityFile` path.
    pub identity_file: Option<PathBuf>,
}

/// Parse concrete host entries from OpenSSH config text.
///
/// Wildcard patterns (`*`, `?`) are skipped because they are templates
/// rather than connectable bookmarks.
#[must_use]
pub fn parse_ssh_config(input: &str) -> Vec<SshHostEntry> {
    let mut entries = Vec::new();
    let mut current: Option<SshHostEntry> = None;

    for raw_line in input.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = split_directive(line) else {
            continue;
        };
        if key.eq_ignore_ascii_case("host") {
            flush_entry(&mut entries, current.take());
            let alias = value.split_whitespace().next().unwrap_or("");
            if !alias.is_empty() && !alias.contains(['*', '?']) {
                current = Some(SshHostEntry {
                    alias: alias.to_string(),
                    hostname: alias.to_string(),
                    user: None,
                    port: 22,
                    identity_file: None,
                });
            }
            continue;
        }
        if let Some(entry) = current.as_mut() {
            apply_directive(entry, key, value);
        }
    }

    flush_entry(&mut entries, current);
    entries
}

fn split_directive(line: &str) -> Option<(&str, &str)> {
    let (key, val) = line.split_once(|c: char| c.is_whitespace() || c == '=')?;
    let trimmed = val.trim().trim_start_matches('=').trim();
    if key.is_empty() || trimmed.is_empty() {
        return None;
    }
    Some((key.trim(), trimmed))
}

fn apply_directive(entry: &mut SshHostEntry, key: &str, value: &str) {
    if key.eq_ignore_ascii_case("hostname") {
        entry.hostname = value.to_string();
    } else if key.eq_ignore_ascii_case("user") {
        entry.user = Some(value.to_string());
    } else if key.eq_ignore_ascii_case("port") {
        if let Ok(port) = value.parse::<u16>() {
            entry.port = port;
        }
    } else if key.eq_ignore_ascii_case("identityfile") {
        entry.identity_file = Some(PathBuf::from(value));
    }
}

fn flush_entry(entries: &mut Vec<SshHostEntry>, entry: Option<SshHostEntry>) {
    if let Some(item) = entry {
        entries.push(item);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::parse_ssh_config;

    #[test]
    fn parses_concrete_hosts_and_skips_wildcards() {
        let raw = r#"
        Host *
            ServerAliveInterval 60

        Host prod # main web server
            HostName 203.0.113.10
            User deploy
            Port 2222
            IdentityFile ~/.ssh/id_ed25519
        "#;

        let hosts = parse_ssh_config(raw);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].alias, "prod");
        assert_eq!(hosts[0].hostname, "203.0.113.10");
        assert_eq!(hosts[0].user.as_deref(), Some("deploy"));
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(
            hosts[0].identity_file,
            Some(PathBuf::from("~/.ssh/id_ed25519"))
        );
    }
}
