//! Pure bookmark importers for WinSCP `.ini` and `rclone.conf` (`N9`, zero extra deps).

use std::collections::HashMap;

use crate::{AuthMethod, Bookmark, ProtocolKind};

/// Parse WinSCP `[Sessions\...]` entries from an exported `.ini` file.
#[must_use]
pub fn parse_winscp_ini(input: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut fields: HashMap<String, String> = HashMap::new();

    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(name) = cur_name.take() {
                if let Some(bm) = build_winscp_bookmark(&name, &fields, out.len()) {
                    out.push(bm);
                }
            }
            fields.clear();
            if let Some(rest) = sec
                .strip_prefix("Sessions\\")
                .or_else(|| sec.strip_prefix("Sessions/"))
            {
                let decoded = decode_winscp_name(rest);
                if !decoded.eq_ignore_ascii_case("Default Settings") {
                    cur_name = Some(decoded);
                }
            }
            continue;
        }
        if cur_name.is_some() {
            if let Some((k, v)) = line.split_once('=') {
                fields.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
    }
    if let Some(name) = cur_name {
        if let Some(bm) = build_winscp_bookmark(&name, &fields, out.len()) {
            out.push(bm);
        }
    }
    out
}

fn build_winscp_bookmark(
    name: &str,
    fields: &HashMap<String, String>,
    idx: usize,
) -> Option<Bookmark> {
    let host = fields.get("hostname")?.trim();
    if host.is_empty() {
        return None;
    }
    let fs_proto = fields
        .get("fsprotocol")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(0);
    let ftps = fields.get("ftps").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
    let protocol = match fs_proto {
        2 => ProtocolKind::WebDav,
        5 => {
            if ftps > 0 {
                ProtocolKind::Ftps
            } else {
                ProtocolKind::Ftp
            }
        }
        6 => ProtocolKind::S3,
        _ => ProtocolKind::Sftp,
    };
    let user = fields
        .get("username")
        .cloned()
        .unwrap_or_default();
    let auth = if protocol == ProtocolKind::S3 {
        AuthMethod::S3AccessKey {
            access_key_id: user.clone(),
        }
    } else if let Some(key) = fields.get("publickeyfile").filter(|s| !s.is_empty()) {
        AuthMethod::SshKey {
            key_path: key.into(),
        }
    } else {
        AuthMethod::Password
    };
    let mut bm = Bookmark::new(
        format!("winscp-{idx}-{}", slugify(name)),
        name.to_string(),
        protocol,
        host.to_string(),
        user,
        auth,
    );
    if let Some(port) = fields.get("portnumber").and_then(|p| p.parse::<u16>().ok()) {
        if port > 0 {
            bm.port = port;
        }
    }
    bm.initial_path = fields
        .get("remotedirectory")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    bm.group = Some("WinSCP".to_string());
    if protocol == ProtocolKind::Ftps && ftps == 1 {
        bm.implicit_tls = true;
    }
    Some(bm)
}

/// Parse remotes from an `rclone.conf` file (`s3`, `webdav`, `ftp`, `sftp`, `drive`).
#[must_use]
pub fn parse_rclone_conf(input: &str) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut fields: HashMap<String, String> = HashMap::new();

    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(name) = cur_name.take() {
                if let Some(bm) = build_rclone_bookmark(&name, &fields, out.len()) {
                    out.push(bm);
                }
            }
            fields.clear();
            let trimmed = sec.trim();
            if !trimmed.is_empty() {
                cur_name = Some(trimmed.to_string());
            }
            continue;
        }
        if cur_name.is_some() {
            if let Some((k, v)) = line.split_once('=') {
                fields.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
    }
    if let Some(name) = cur_name {
        if let Some(bm) = build_rclone_bookmark(&name, &fields, out.len()) {
            out.push(bm);
        }
    }
    out
}

fn build_rclone_bookmark(
    name: &str,
    fields: &HashMap<String, String>,
    idx: usize,
) -> Option<Bookmark> {
    let kind = fields.get("type")?.trim().to_ascii_lowercase();
    let (protocol, host, user, auth) = match kind.as_str() {
        "sftp" => {
            let host = fields.get("host")?.trim().to_string();
            let user = fields.get("user").cloned().unwrap_or_default();
            let auth = match fields.get("key_file").filter(|s| !s.is_empty()) {
                Some(k) => AuthMethod::SshKey { key_path: k.into() },
                None => AuthMethod::Password,
            };
            (ProtocolKind::Sftp, host, user, auth)
        }
        "ftp" => {
            let host = fields.get("host")?.trim().to_string();
            let user = fields.get("user").cloned().unwrap_or_default();
            let is_tls = fields
                .get("tls")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                || fields
                    .get("explicit_tls")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"));
            let proto = if is_tls {
                ProtocolKind::Ftps
            } else {
                ProtocolKind::Ftp
            };
            (proto, host, user, AuthMethod::Password)
        }
        "webdav" => {
            let url = fields.get("url")?.trim();
            let host = strip_scheme(url).split('/').next().unwrap_or(url).to_string();
            let user = fields.get("user").cloned().unwrap_or_default();
            (ProtocolKind::WebDav, host, user, AuthMethod::Password)
        }
        "s3" => {
            let ep = fields
                .get("endpoint")
                .cloned()
                .unwrap_or_else(|| "s3.amazonaws.com".to_string());
            let host = strip_scheme(&ep).split('/').next().unwrap_or(&ep).to_string();
            let access_key_id = fields.get("access_key_id").cloned().unwrap_or_default();
            (
                ProtocolKind::S3,
                host,
                access_key_id.clone(),
                AuthMethod::S3AccessKey { access_key_id },
            )
        }
        "local" => (
            ProtocolKind::Local,
            "localhost".to_string(),
            String::new(),
            AuthMethod::Password,
        ),
        _ => return None,
    };
    let mut bm = Bookmark::new(
        format!("rclone-{idx}-{}", slugify(name)),
        name.to_string(),
        protocol,
        host,
        user,
        auth,
    );
    if let Some(port) = fields.get("port").and_then(|p| p.parse::<u16>().ok()) {
        if port > 0 {
            bm.port = port;
        }
    }
    bm.region = fields.get("region").filter(|s| !s.is_empty()).cloned();
    bm.endpoint = fields.get("endpoint").filter(|s| !s.is_empty()).cloned();
    bm.bucket = fields.get("bucket").filter(|s| !s.is_empty()).cloned();
    bm.initial_path = match kind.as_str() {
        "webdav" => fields.get("url").and_then(|u| {
            let rest = strip_scheme(u);
            rest.find('/').map(|i| rest[i..].to_string())
        }),
        "local" => fields.get("path").cloned(),
        _ => None,
    };
    bm.group = Some("rclone".to_string());
    Some(bm)
}

fn decode_winscp_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &raw[i + 1..i + 3];
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn strip_scheme(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
}

/// Produce a short ASCII slug for imported bookmark IDs.
#[must_use]
pub fn slugify(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "import".to_string()
    } else {
        trimmed.chars().take(24).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_winscp_ini_sessions() {
        let ini = r#"
[Sessions\Default Settings]
HostName=ignored
[Sessions\Prod%20Web]
HostName=prod.example.com
UserName=deploy
PortNumber=2222
FSProtocol=0
RemoteDirectory=/var/www
"#;
        let bms = parse_winscp_ini(ini);
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].name, "Prod Web");
        assert_eq!(bms[0].port, 2222);
        assert_eq!(bms[0].protocol, ProtocolKind::Sftp);
        assert_eq!(bms[0].initial_path.as_deref(), Some("/var/www"));
    }

    #[test]
    fn parses_rclone_remotes() {
        let conf = r#"
[r2]
type = s3
endpoint = https://acct.r2.cloudflarestorage.com
region = auto
access_key_id = AKIAEXAMPLE

[cloud]
type = webdav
url = https://cloud.example.org/remote.php/dav/files/me/
user = me
"#;
        let bms = parse_rclone_conf(conf);
        assert_eq!(bms.len(), 2);
        assert_eq!(bms[0].protocol, ProtocolKind::S3);
        assert_eq!(bms[0].region.as_deref(), Some("auto"));
        assert_eq!(bms[1].protocol, ProtocolKind::WebDav);
        assert_eq!(bms[1].host, "cloud.example.org");
    }
}
