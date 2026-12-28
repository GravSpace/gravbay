//! Bookmark importers (FileZilla XML, Cyberduck plist) and `GBE1` encrypted backup helpers (`N9`).

use gravbay_core::{AuthMethod, Bookmark, CoreError, CoreResult, ProtocolKind};

/// Parse FileZilla `sitemanager.xml` bookmarks (requires `webdav` feature for `quick-xml`).
#[cfg(feature = "webdav")]
pub fn parse_filezilla_xml(input: &str) -> CoreResult<Vec<Bookmark>> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(input);
    reader.config_mut().trim_text(true);
    let mut out = Vec::new();
    let mut in_server = false;
    let mut tag = String::new();
    let mut host = String::new();
    let mut port = 0_u16;
    let mut proto_code = 0_u8;
    let mut user = String::new();
    let mut name = String::new();
    let mut remote_dir = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let n = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if n == "Server" {
                    in_server = true;
                    host.clear();
                    port = 0;
                    proto_code = 0;
                    user.clear();
                    name.clear();
                    remote_dir.clear();
                } else if in_server {
                    tag = n;
                }
            }
            Ok(Event::Text(t)) if in_server => {
                let val = t.decode().unwrap_or_default().into_owned();
                match tag.as_str() {
                    "Host" => host = val,
                    "Port" => port = val.parse().unwrap_or(0),
                    "Protocol" => proto_code = val.parse().unwrap_or(0),
                    "User" => user = val,
                    "Name" => name = val,
                    "RemoteDir" => remote_dir = decode_filezilla_dir(&val),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let n = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if n == "Server" && in_server {
                    in_server = false;
                    if !host.is_empty() {
                        let protocol = match proto_code {
                            1 => ProtocolKind::Sftp,
                            3 | 4 => ProtocolKind::Ftps,
                            5 | 6 => ProtocolKind::WebDav,
                            _ => ProtocolKind::Ftp,
                        };
                        let label = if name.is_empty() {
                            host.clone()
                        } else {
                            name.clone()
                        };
                        let mut bm = Bookmark::new(
                            format!("fz-{}-{}", out.len(), gravbay_core::slugify(&label)),
                            label,
                            protocol,
                            host.clone(),
                            user.clone(),
                            AuthMethod::Password,
                        );
                        if port > 0 {
                            bm.port = port;
                        }
                        if protocol == ProtocolKind::Ftps && proto_code == 3 {
                            bm.implicit_tls = true;
                        }
                        if !remote_dir.is_empty() {
                            bm.initial_path = Some(remote_dir.clone());
                        }
                        bm.group = Some("FileZilla".to_string());
                        out.push(bm);
                    }
                }
                tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(CoreError::Config {
                    message: format!("invalid FileZilla XML: {err}"),
                });
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Parse a Cyberduck `.duck` XML property list bookmark.
#[cfg(feature = "webdav")]
pub fn parse_cyberduck_duck(input: &str) -> CoreResult<Option<Bookmark>> {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    use std::collections::HashMap;

    let mut reader = Reader::from_str(input);
    reader.config_mut().trim_text(true);
    let mut map: HashMap<String, String> = HashMap::new();
    let mut pending_key: Option<String> = None;
    let mut in_key = false;
    let mut in_val = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"key" => in_key = true,
                b"string" | b"integer" => in_val = true,
                _ => {}
            },
            Ok(Event::Text(t)) => {
                let txt = t.decode().unwrap_or_default().into_owned();
                if in_key {
                    pending_key = Some(txt);
                } else if in_val {
                    if let Some(k) = pending_key.take() {
                        map.insert(k, txt);
                    }
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"key" => in_key = false,
                b"string" | b"integer" => in_val = false,
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(CoreError::Config {
                    message: format!("invalid Cyberduck .duck plist: {err}"),
                });
            }
            _ => {}
        }
    }

    let Some(host) = map.get("Hostname").filter(|s| !s.is_empty()).cloned() else {
        return Ok(None);
    };
    let proto_raw = map
        .get("Protocol")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let protocol = match proto_raw.as_str() {
        "sftp" => ProtocolKind::Sftp,
        "ftps" => ProtocolKind::Ftps,
        "ftp" => ProtocolKind::Ftp,
        "dav" | "davs" | "webdav" => ProtocolKind::WebDav,
        "s3" => ProtocolKind::S3,
        _ => ProtocolKind::Sftp,
    };
    let label = map
        .get("Nickname")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| host.clone());
    let user = map.get("Username").cloned().unwrap_or_default();
    let auth = if protocol == ProtocolKind::S3 {
        AuthMethod::S3AccessKey {
            access_key_id: user.clone(),
        }
    } else {
        AuthMethod::Password
    };
    let mut bm = Bookmark::new(
        format!("duck-{}", gravbay_core::slugify(&label)),
        label,
        protocol,
        host,
        user,
        auth,
    );
    if let Some(port) = map.get("Port").and_then(|p| p.parse::<u16>().ok()) {
        if port > 0 {
            bm.port = port;
        }
    }
    bm.initial_path = map.get("Path").filter(|s| !s.is_empty()).cloned();
    bm.group = Some("Cyberduck".to_string());
    Ok(Some(bm))
}

/// Auto-detect and parse bookmarks from FileZilla XML, Cyberduck `.duck`, WinSCP `.ini`, or `rclone.conf`.
pub fn import_foreign_bookmarks(file_name: &str, content: &str) -> CoreResult<Vec<Bookmark>> {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".ini") {
        return Ok(gravbay_core::parse_winscp_ini(content));
    }
    if lower.ends_with(".conf") || lower.contains("rclone") {
        return Ok(gravbay_core::parse_rclone_conf(content));
    }
    #[cfg(feature = "webdav")]
    {
        if lower.ends_with(".duck") || content.contains("<plist") {
            return Ok(parse_cyberduck_duck(content)?.into_iter().collect());
        }
        if lower.ends_with(".xml") || content.contains("<FileZilla3") || content.contains("<Servers>")
        {
            return parse_filezilla_xml(content);
        }
    }
    Err(CoreError::Config {
        message: format!("unrecognized bookmark import format: {file_name}"),
    })
}

/// Encrypt a bookmark export JSON payload into a standalone `GBE1` binary blob (`N9`).
#[cfg(feature = "crypto")]
pub fn seal_backup_gbe1(
    json_bytes: &[u8],
    passphrase: &gravbay_core::SecretString,
) -> CoreResult<Vec<u8>> {
    if json_bytes.is_empty() {
        crate::crypto::encrypt_empty(passphrase)
    } else {
        crate::crypto::encrypt_bytes(json_bytes, passphrase)
    }
}

/// Decrypt a `GBE1`-encrypted bookmark backup back into UTF-8 JSON bytes (`N9`).
#[cfg(feature = "crypto")]
pub fn open_backup_gbe1(
    ciphertext: &[u8],
    passphrase: &gravbay_core::SecretString,
) -> CoreResult<Vec<u8>> {
    crate::crypto::decrypt_all_bytes(ciphertext, passphrase)
}

/// Returns `true` when `bytes` begins with the `GBE1` magic header.
#[cfg(feature = "crypto")]
#[must_use]
pub fn is_gbe1_backup(bytes: &[u8]) -> bool {
    crate::crypto::is_encrypted_prefix(bytes)
}

#[cfg(feature = "webdav")]
fn decode_filezilla_dir(raw: &str) -> String {
    // FileZilla encodes POSIX paths as `1 0 3 var 3 www`
    let mut tokens = raw.split_whitespace();
    if tokens.next() != Some("1") {
        return raw.trim().to_string();
    }
    let _prefix_len = tokens.next();
    let mut parts = Vec::new();
    while let (Some(_len), Some(seg)) = (tokens.next(), tokens.next()) {
        parts.push(seg);
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

#[cfg(all(test, feature = "webdav", feature = "crypto"))]
mod tests {
    use super::*;

    #[test]
    fn parses_filezilla_and_cyberduck() {
        let fz = r#"<FileZilla3><Servers><Server>
<Host>example.org</Host><Port>22</Port><Protocol>1</Protocol><User>alice</User>
<Name>Prod</Name><RemoteDir>1 0 3 var 3 www</RemoteDir>
</Server></Servers></FileZilla3>"#;
        let bms = parse_filezilla_xml(fz).expect("filezilla");
        assert_eq!(bms.len(), 1);
        assert_eq!(bms[0].protocol, ProtocolKind::Sftp);
        assert_eq!(bms[0].initial_path.as_deref(), Some("/var/www"));

        let duck = r#"<plist><dict>
<key>Protocol</key><string>davs</string>
<key>Hostname</key><string>cloud.local</string>
<key>Nickname</key><string>MyCloud</string>
<key>Username</key><string>bob</string>
<key>Path</key><string>/dav</string>
</dict></plist>"#;
        let bm = parse_cyberduck_duck(duck).expect("duck").expect("some");
        assert_eq!(bm.protocol, ProtocolKind::WebDav);
        assert_eq!(bm.name, "MyCloud");
    }

    #[test]
    fn roundtrips_gbe1_backup_blob() {
        let pw = gravbay_core::SecretString::new("correct-horse-battery".to_string());
        let plain = br#"{"version":1,"groups":[],"bookmarks":[]}"#;
        let ct = seal_backup_gbe1(plain, &pw).expect("seal");
        assert!(is_gbe1_backup(&ct));
        let opened = open_backup_gbe1(&ct, &pw).expect("open");
        assert_eq!(opened, plain);
    }
}
