//! S3/MinIO canned object ACL helpers (`get_object_acl` and `put_object_acl`).

use aws_sdk_s3::types::{ObjectCannedAcl, Permission};
use aws_sdk_s3::Client;
use gravbay_core::{CoreError, CoreResult, RemotePath};

use super::error::map_s3_err;
use super::keys::path_to_key;

const ALL_USERS_URI: &str = "http://acs.amazonaws.com/groups/global/AllUsers";
const AUTH_USERS_URI: &str = "http://acs.amazonaws.com/groups/global/AuthenticatedUsers";

/// Parse a user-facing ACL name into an AWS SDK [`ObjectCannedAcl`].
pub(crate) fn parse_canned_acl(raw: &str) -> CoreResult<ObjectCannedAcl> {
    match raw.trim() {
        "private" => Ok(ObjectCannedAcl::Private),
        "public-read" => Ok(ObjectCannedAcl::PublicRead),
        "public-read-write" => Ok(ObjectCannedAcl::PublicReadWrite),
        "authenticated-read" => Ok(ObjectCannedAcl::AuthenticatedRead),
        other => Err(CoreError::Config {
            message: format!("unsupported S3 ACL: {other}"),
        }),
    }
}

/// Infer the closest canned ACL string from raw S3 grants.
pub(crate) fn infer_canned_acl(grants: &[(Option<&str>, Option<&Permission>)]) -> &'static str {
    let mut all_read = false;
    let mut all_write = false;
    let mut auth_read = false;
    for (uri, perm) in grants {
        match (*uri, *perm) {
            (Some(ALL_USERS_URI), Some(Permission::Read)) => all_read = true,
            (Some(ALL_USERS_URI), Some(Permission::Write)) => all_write = true,
            (Some(AUTH_USERS_URI), Some(Permission::Read)) => auth_read = true,
            _ => {}
        }
    }
    if all_read && all_write {
        "public-read-write"
    } else if all_read {
        "public-read"
    } else if auth_read {
        "authenticated-read"
    } else {
        "private"
    }
}

/// Query the current object ACL on S3/MinIO, returning `Ok(None)` if ACL APIs are unavailable.
pub(crate) async fn fetch_object_acl(
    client: &Client,
    bucket: &str,
    path: &RemotePath,
) -> CoreResult<Option<String>> {
    if path.is_root() {
        return Ok(None);
    }
    let key = path_to_key(path);
    match client.get_object_acl().bucket(bucket).key(key).send().await {
        Ok(out) => {
            let pairs: Vec<(Option<&str>, Option<&Permission>)> = out
                .grants()
                .iter()
                .map(|g| (g.grantee().and_then(|gr| gr.uri()), g.permission()))
                .collect();
            Ok(Some(infer_canned_acl(&pairs).to_string()))
        }
        Err(_) => Ok(None),
    }
}

/// Apply a canned ACL to an S3/MinIO object key.
pub(crate) async fn apply_object_acl(
    client: &Client,
    bucket: &str,
    path: &RemotePath,
    acl: &str,
) -> CoreResult<()> {
    let canned = parse_canned_acl(acl)?;
    client
        .put_object_acl()
        .bucket(bucket)
        .key(path_to_key(path))
        .acl(canned)
        .send()
        .await
        .map_err(|e| map_s3_err(path.as_str(), e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_canned_acls_from_grants() {
        assert_eq!(infer_canned_acl(&[]), "private");
        assert_eq!(
            infer_canned_acl(&[(Some(ALL_USERS_URI), Some(&Permission::Read))]),
            "public-read"
        );
        assert_eq!(
            infer_canned_acl(&[
                (Some(ALL_USERS_URI), Some(&Permission::Read)),
                (Some(ALL_USERS_URI), Some(&Permission::Write)),
            ]),
            "public-read-write"
        );
        assert_eq!(
            infer_canned_acl(&[(Some(AUTH_USERS_URI), Some(&Permission::Read))]),
            "authenticated-read"
        );
    }

    #[test]
    fn rejects_unknown_canned_acl() {
        assert!(parse_canned_acl("private").is_ok());
        assert!(parse_canned_acl("public-read").is_ok());
        assert!(parse_canned_acl("world-exec").is_err());
    }
}
