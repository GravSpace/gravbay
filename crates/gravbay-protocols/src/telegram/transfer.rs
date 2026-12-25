//! Multi-part streaming reader/writer for Telegram Drive (auto-split/join > 2 GB).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use grammers_client::client::DownloadIter;
use grammers_client::message::InputMessage;
use grammers_client::Client;
use grammers_mtsender::InvocationError;
use grammers_session::types::PeerRef;
use gravbay_core::{CoreError, CoreResult, RemoteReader, RemoteWriter};
use tokio::fs::{self, File};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;

use super::auth::map_inv_err;
use super::caption::{format_caption_message, CaptionMeta};
use super::index::{DriveFileMeta, DriveIndex, DrivePart};

/// Maximum Telegram document chunk size (~1.9 GiB, safely under the 2 GB standard limit).
pub(super) const MAX_PART_SIZE: u64 = 1_900 * 1024 * 1024;
const DOWNLOAD_CHUNK_SIZE: u64 = 512 * 1024;
const MAX_FLOOD_SLEEP_SECS: u64 = 60;

/// Retry a Telegram RPC when hit by a bounded `FLOOD_WAIT_X` response.
pub(super) async fn with_flood_wait<T, F, Fut>(mut op: F) -> CoreResult<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, InvocationError>>,
{
    for attempt in 0..3 {
        match op().await {
            Ok(v) => return Ok(v),
            Err(InvocationError::Rpc(ref rpc)) if rpc.is("FLOOD_WAIT") && attempt < 2 => {
                let wait = u64::from(rpc.value.unwrap_or(2)).min(MAX_FLOOD_SLEEP_SECS);
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
            Err(err) => return Err(map_inv_err(err)),
        }
    }
    Err(CoreError::Timeout {
        operation: "Telegram flood wait retry".to_string(),
    })
}

/// Pure helper mapping a byte `offset` to `(part_vec_index, intra_part_offset)`.
pub(super) fn locate_part(parts: &[DrivePart], offset: u64) -> Option<(usize, u64)> {
    let mut cursor = 0_u64;
    for (idx, part) in parts.iter().enumerate() {
        let end = cursor.saturating_add(part.size);
        if offset < end {
            return Some((idx, offset - cursor));
        }
        cursor = end;
    }
    None
}

/// Multi-part streaming reader joining `DrivePart` messages seamlessly.
pub(super) struct TelegramReader {
    client: Client,
    peer: PeerRef,
    parts: Vec<DrivePart>,
    part_idx: usize,
    intra_skip: u64,
    iter: Option<DownloadIter>,
    pending: Vec<u8>,
    cursor: usize,
}

impl TelegramReader {
    pub(super) fn open(client: Client, peer: PeerRef, parts: Vec<DrivePart>, offset: u64) -> Self {
        let (part_idx, intra_skip) = locate_part(&parts, offset).unwrap_or((parts.len(), 0));
        Self {
            client,
            peer,
            parts,
            part_idx,
            intra_skip,
            iter: None,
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
        let chunks_to_skip = (self.intra_skip / DOWNLOAD_CHUNK_SIZE) as i32;
        self.intra_skip %= DOWNLOAD_CHUNK_SIZE;
        let mut iter = self.client.iter_download(&media);
        if chunks_to_skip > 0 {
            iter = iter.skip_chunks(chunks_to_skip);
        }
        self.iter = Some(iter);
        self.part_idx += 1;
        Ok(true)
    }
}

#[async_trait]
impl RemoteReader for TelegramReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        while self.cursor >= self.pending.len() {
            if self.iter.is_none() && !self.open_next_part().await? {
                return Ok(Vec::new());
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

/// Callback invoked when a Telegram upload completes so the manifest can be updated.
pub(super) type OnFinishFn = Arc<
    dyn Fn(
            DriveFileMeta,
            Vec<i32>,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = CoreResult<()>> + Send>>
        + Send
        + Sync,
>;

/// Multi-part streaming writer spooling each ≤1.9 GiB chunk to a temp file before upload.
pub(super) struct TelegramWriter {
    client: Client,
    peer: PeerRef,
    remote_path: String,
    file_name: String,
    expected_size: Option<u64>,
    part_buf: Option<(PathBuf, File, u64)>,
    uploaded: Vec<DrivePart>,
    total_written: u64,
    next_part_index: u32,
    on_finish: OnFinishFn,
    index: Arc<Mutex<DriveIndex>>,
}

impl TelegramWriter {
    pub(super) fn new(
        client: Client,
        peer: PeerRef,
        remote_path: String,
        file_name: String,
        expected_size: Option<u64>,
        index: Arc<Mutex<DriveIndex>>,
        on_finish: OnFinishFn,
    ) -> Self {
        Self {
            client,
            peer,
            remote_path,
            file_name,
            expected_size,
            part_buf: None,
            uploaded: Vec::new(),
            total_written: 0,
            next_part_index: 0,
            on_finish,
            index,
        }
    }

    async fn ensure_temp_file(&mut self) -> CoreResult<&mut (PathBuf, File, u64)> {
        if self.part_buf.is_none() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let tmp = std::env::temp_dir().join(format!(
                "gravbay-tg-{}-{}-{nanos}.part",
                std::process::id(),
                self.next_part_index
            ));
            let file = File::create(&tmp).await?;
            self.part_buf = Some((tmp, file, 0));
        }
        self.part_buf.as_mut().ok_or_else(|| CoreError::Connection {
            message: "temp upload buffer missing".to_string(),
        })
    }

    async fn flush_current_part(&mut self, final_part: bool) -> CoreResult<()> {
        let Some((tmp_path, mut file, part_len)) = self.part_buf.take() else {
            if final_part && self.uploaded.is_empty() {
                return self.upload_empty_file().await;
            }
            return Ok(());
        };
        file.flush().await?;
        drop(file);

        let part_idx = self.next_part_index;
        self.next_part_index += 1;
        let total_size = self.expected_size.unwrap_or(self.total_written);
        let planned_parts = total_size.max(1).div_ceil(MAX_PART_SIZE) as u32;
        let part_name = if planned_parts > 1 {
            format!("{}.part{:03}", self.file_name, part_idx + 1)
        } else {
            self.file_name.clone()
        };

        let mut reader = File::open(&tmp_path).await?;
        reader.seek(std::io::SeekFrom::Start(0)).await?;
        let uploaded = self
            .client
            .upload_stream(&mut reader, part_len as usize, part_name)
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Telegram upload failed for {}: {e}", self.remote_path),
            });
        drop(reader);
        let _ = fs::remove_file(&tmp_path).await;
        let uploaded = uploaded?;

        let caption = format_caption_message(&CaptionMeta {
            path: self.remote_path.clone(),
            size: total_size,
            part: part_idx,
            parts: planned_parts.max(part_idx + 1),
            part_size: part_len,
        });
        let client = self.client.clone();
        let peer = self.peer;
        let msg = with_flood_wait(|| {
            let input = InputMessage::new()
                .text(caption.text.clone())
                .fmt_entities(caption.entities.clone())
                .document(uploaded.clone());
            client.send_message(peer, input)
        })
        .await?;
        self.uploaded.push(DrivePart {
            index: part_idx,
            message_id: msg.id(),
            size: part_len,
        });
        Ok(())
    }

    async fn upload_empty_file(&mut self) -> CoreResult<()> {
        let caption = format_caption_message(&CaptionMeta {
            path: self.remote_path.clone(),
            size: 0,
            part: 0,
            parts: 1,
            part_size: 0,
        });
        let mut empty = std::io::Cursor::new(Vec::<u8>::new());
        let uploaded = self
            .client
            .upload_stream(&mut empty, 0, self.file_name.clone())
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Telegram empty upload failed: {e}"),
            })?;
        let client = self.client.clone();
        let peer = self.peer;
        let msg = with_flood_wait(|| {
            let input = InputMessage::new()
                .text(caption.text.clone())
                .fmt_entities(caption.entities.clone())
                .document(uploaded.clone());
            client.send_message(peer, input)
        })
        .await?;
        self.uploaded.push(DrivePart {
            index: 0,
            message_id: msg.id(),
            size: 0,
        });
        Ok(())
    }
}

#[async_trait]
impl RemoteWriter for TelegramWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        let mut rem = data;
        while !rem.is_empty() {
            let (take, reached_cap) = {
                let (_, file, cur_len) = self.ensure_temp_file().await?;
                let room = MAX_PART_SIZE.saturating_sub(*cur_len) as usize;
                let take = rem.len().min(room);
                file.write_all(&rem[..take]).await?;
                *cur_len += take as u64;
                (take, *cur_len >= MAX_PART_SIZE)
            };
            self.total_written += take as u64;
            rem = &rem[take..];
            if reached_cap {
                self.flush_current_part(false).await?;
            }
        }
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        self.flush_current_part(true).await?;
        let meta = DriveFileMeta {
            size: self.total_written,
            modified_unix: Some(Utc::now().timestamp()),
            parts: std::mem::take(&mut self.uploaded),
        };
        let old_ids = {
            let mut idx = self.index.lock().await;
            let path = gravbay_core::RemotePath::parse(&self.remote_path)?;
            idx.upsert_file(&path, meta.clone())
        };
        (self.on_finish)(meta, old_ids).await
    }

    async fn abort(mut self: Box<Self>) -> CoreResult<()> {
        if let Some((tmp, _, _)) = self.part_buf.take() {
            let _ = fs::remove_file(&tmp).await;
        }
        if !self.uploaded.is_empty() {
            let ids: Vec<i32> = self.uploaded.iter().map(|p| p.message_id).collect();
            let _ = self.client.delete_messages(self.peer, &ids).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{locate_part, DrivePart};

    #[test]
    fn locate_part_resolves_cross_boundary_offsets() {
        let parts = vec![
            DrivePart {
                index: 0,
                message_id: 1,
                size: 100,
            },
            DrivePart {
                index: 1,
                message_id: 2,
                size: 50,
            },
        ];
        assert_eq!(locate_part(&parts, 0), Some((0, 0)));
        assert_eq!(locate_part(&parts, 99), Some((0, 99)));
        assert_eq!(locate_part(&parts, 100), Some((1, 0)));
        assert_eq!(locate_part(&parts, 149), Some((1, 49)));
        assert_eq!(locate_part(&parts, 150), None);
    }
}
