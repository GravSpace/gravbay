//! Multi-part streaming reader joining `DrivePart` messages with transparent `GBE1` decryption.

use std::sync::Arc;

use async_trait::async_trait;
use grammers_client::client::DownloadIter;
use grammers_client::Client;
use grammers_session::types::PeerRef;
use gravbay_core::{CoreError, CoreResult, RemoteReader, SecretString};

use super::auth::map_inv_err;
use super::crypto::{is_encrypted_prefix, HEADER_LEN};
use super::gravspace_crypto::{is_gvtg_prefix, GvtgDecryptState, GVTG_HEADER_SIZE};
use super::gravspace_db::GravspaceCatalog;
use super::index::DrivePart;
use super::reader_crypto::{open_decrypt_state, DecryptState};
use super::transfer::{locate_part, with_flood_wait};

const DOWNLOAD_CHUNK_SIZE: u64 = 512 * 1024;

enum ReaderCipher {
    Gbe1(DecryptState),
    Gvtg(GvtgDecryptState),
}

impl ReaderCipher {
    fn needs_raw(&self) -> bool {
        match self {
            Self::Gbe1(s) => s.needs_raw(),
            Self::Gvtg(s) => s.needs_raw(),
        }
    }
    fn push_raw(&mut self, bytes: &[u8]) {
        match self {
            Self::Gbe1(s) => s.push_raw(bytes),
            Self::Gvtg(s) => s.push_raw(bytes),
        }
    }
    fn mark_eof(&mut self) {
        match self {
            Self::Gbe1(s) => s.mark_eof(),
            Self::Gvtg(s) => s.mark_eof(),
        }
    }
    fn is_done(&self) -> bool {
        match self {
            Self::Gbe1(s) => s.is_done(),
            Self::Gvtg(s) => s.is_done(),
        }
    }
    fn next_plaintext(&mut self) -> CoreResult<Option<Vec<u8>>> {
        match self {
            Self::Gbe1(s) => s.next_plaintext(),
            Self::Gvtg(s) => s.next_plaintext(),
        }
    }
}

/// Multi-part streaming reader supporting `GBE1`, `GVTG` (`storage-object`), and plaintext parts.
pub(super) struct TelegramReader {
    client: Client,
    peer: PeerRef,
    parts: Vec<DrivePart>,
    part_idx: usize,
    intra_skip: u64,
    iter: Option<DownloadIter>,
    decrypt: Option<ReaderCipher>,
    encryption_passphrase: Option<SecretString>,
    gravspace: Option<Arc<GravspaceCatalog>>,
    pending: Vec<u8>,
    cursor: usize,
}

impl TelegramReader {
    pub(super) fn open(
        client: Client,
        peer: PeerRef,
        parts: Vec<DrivePart>,
        offset: u64,
        encryption_passphrase: Option<SecretString>,
        gravspace: Option<Arc<GravspaceCatalog>>,
    ) -> Self {
        let (part_idx, intra_skip) = locate_part(&parts, offset).unwrap_or((parts.len(), 0));
        Self {
            client,
            peer,
            parts,
            part_idx,
            intra_skip,
            iter: None,
            decrypt: None,
            encryption_passphrase,
            gravspace,
            pending: Vec::new(),
            cursor: 0,
        }
    }

    async fn open_next_part(&mut self) -> CoreResult<bool> {
        let Some(part) = self.parts.get(self.part_idx) else {
            return Ok(false);
        };
        let msg_id = part.message_id;
        let client = self.client.clone();
        let peer = self.peer;
        let ids = [msg_id];
        let msgs = with_flood_wait(|| client.get_messages_by_id(peer, &ids)).await?;
        let Some(Some(msg)) = msgs.into_iter().next() else {
            return Err(CoreError::NotFound {
                path: format!("telegram message {msg_id}"),
            });
        };
        let Some(media) = msg.media() else {
            return Err(CoreError::Connection {
                message: format!("telegram message {msg_id} has no media payload"),
            });
        };

        let mut iter = self.client.iter_download(&media);
        let Some(mut first) = iter.next().await.map_err(map_inv_err)? else {
            self.part_idx += 1;
            return Ok(true);
        };
        if is_encrypted_prefix(&first) {
            while first.len() < HEADER_LEN {
                match iter.next().await.map_err(map_inv_err)? {
                    Some(more) => first.extend_from_slice(&more),
                    None => break,
                }
            }
            let (dec, skip_opt) = open_decrypt_state(
                &first,
                self.encryption_passphrase.as_ref(),
                self.intra_skip,
                DOWNLOAD_CHUNK_SIZE,
            )
            .await?;
            self.intra_skip = 0;
            if let Some(skip_chunks) = skip_opt {
                iter = self.client.iter_download(&media).skip_chunks(skip_chunks);
            }
            self.decrypt = Some(ReaderCipher::Gbe1(dec));
            self.iter = Some(iter);
            self.part_idx += 1;
            return Ok(true);
        }
        if is_gvtg_prefix(&first) {
            while first.len() < GVTG_HEADER_SIZE {
                match iter.next().await.map_err(map_inv_err)? {
                    Some(more) => first.extend_from_slice(&more),
                    None => break,
                }
            }
            let Some(cat) = self.gravspace.as_ref() else {
                return Err(CoreError::AuthFailed {
                    target: "Gravspace".to_string(),
                    reason: "GVTG encrypted file requires storage-object telegram.db path in bookmark settings".to_string(),
                });
            };
            let (dek, uid, p_idx) = cat.resolve_dek(msg_id, self.encryption_passphrase.as_ref()).await?;
            let dec = GvtgDecryptState::new(&first, &dek, &uid, p_idx)?;
            if self.intra_skip > 0 {
                return Err(CoreError::Unsupported { operation: "ranged seek on GVTG file", protocol: "Telegram" });
            }
            self.decrypt = Some(ReaderCipher::Gvtg(dec));
            self.iter = Some(iter);
            self.part_idx += 1;
            return Ok(true);
        }

        // Legacy plaintext fallback (transparent backward compatibility).
        self.decrypt = None;
        let chunks_to_skip = (self.intra_skip / DOWNLOAD_CHUNK_SIZE) as i32;
        self.intra_skip %= DOWNLOAD_CHUNK_SIZE;
        if chunks_to_skip > 0 {
            iter = self.client.iter_download(&media).skip_chunks(chunks_to_skip);
        } else {
            self.pending = first;
            self.cursor = 0;
        }
        self.iter = Some(iter);
        self.part_idx += 1;
        Ok(true)
    }

    async fn read_next_encrypted(&mut self) -> CoreResult<Option<Vec<u8>>> {
        loop {
            let needs_raw = self.decrypt.as_ref().is_some_and(ReaderCipher::needs_raw);
            if needs_raw {
                let next = match self.iter.as_mut() {
                    Some(it) => it.next().await.map_err(map_inv_err)?,
                    None => None,
                };
                if let Some(dec) = self.decrypt.as_mut() {
                    match next {
                        Some(chunk) => dec.push_raw(&chunk),
                        None => dec.mark_eof(),
                    }
                }
                continue;
            }
            let out = match self.decrypt.as_mut() {
                Some(dec) => dec.next_plaintext()?,
                None => return Ok(None),
            };
            let done = self.decrypt.as_ref().is_none_or(ReaderCipher::is_done);
            if done {
                self.decrypt = None;
                self.iter = None;
            }
            match out {
                Some(bytes) if bytes.is_empty() && !done => continue,
                Some(bytes) if bytes.is_empty() => return Ok(None),
                other => return Ok(other),
            }
        }
    }
}

#[async_trait]
impl RemoteReader for TelegramReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        while self.cursor >= self.pending.len() {
            if self.iter.is_none() && self.decrypt.is_none() && !self.open_next_part().await? {
                return Ok(Vec::new());
            }
            if self.cursor < self.pending.len() {
                break;
            }
            if self.decrypt.is_some() {
                if let Some(chunk) = self.read_next_encrypted().await? {
                    if chunk.len() <= max_len {
                        return Ok(chunk);
                    }
                    self.pending = chunk;
                    self.cursor = 0;
                }
                continue;
            }
            let next = match self.iter.as_mut() {
                Some(it) => it.next().await.map_err(map_inv_err)?,
                None => None,
            };
            match next {
                Some(chunk) => {
                    if self.intra_skip > 0 {
                        let drop_n = self.intra_skip.min(chunk.len() as u64) as usize;
                        self.intra_skip -= drop_n as u64;
                        if drop_n >= chunk.len() {
                            continue;
                        }
                        self.pending = chunk[drop_n..].to_vec();
                    } else if chunk.len() <= max_len {
                        return Ok(chunk);
                    } else {
                        self.pending = chunk;
                    }
                    self.cursor = 0;
                }
                None => {
                    self.iter = None;
                }
            }
        }
        let end = (self.cursor + max_len).min(self.pending.len());
        if self.cursor == 0 && end == self.pending.len() {
            Ok(std::mem::take(&mut self.pending))
        } else {
            let slice = self.pending[self.cursor..end].to_vec();
            self.cursor = end;
            if self.cursor >= self.pending.len() {
                self.pending.clear();
                self.cursor = 0;
            }
            Ok(slice)
        }
    }
}
