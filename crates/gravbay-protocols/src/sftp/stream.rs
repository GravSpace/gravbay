//! Persistent SFTP streaming reader and writer handles.

use std::io::SeekFrom;

use async_trait::async_trait;
use gravbay_core::{CoreError, CoreResult, RemoteReader, RemoteWriter};
use russh_sftp::client::fs::File;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::client::map_sftp_err;

fn map_io_err(op: &str, path: &str, err: std::io::Error) -> CoreError {
    if err.kind() == std::io::ErrorKind::TimedOut {
        CoreError::Timeout {
            operation: format!("SFTP {op} {path}"),
        }
    } else {
        CoreError::Io(err)
    }
}

/// Persistent SFTP read handle supporting resume offset and internal read-ahead.
pub(super) struct SftpReader {
    file: File,
    path: String,
}

impl SftpReader {
    pub(super) async fn open(sftp: &SftpSession, path: &str, offset: u64) -> CoreResult<Self> {
        let mut file = sftp
            .open(path)
            .await
            .map_err(|err| map_sftp_err(path, err))?;
        if offset > 0 {
            file.seek(SeekFrom::Start(offset))
                .await
                .map_err(|err| map_io_err("seek", path, err))?;
        }
        Ok(Self {
            file,
            path: path.to_string(),
        })
    }
}

#[async_trait]
impl RemoteReader for SftpReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        let mut buf = vec![0_u8; max_len];
        let read = self
            .file
            .read(&mut buf)
            .await
            .map_err(|err| map_io_err("read", &self.path, err))?;
        buf.truncate(read);
        Ok(buf)
    }
}

/// Persistent SFTP write handle supporting overwrite truncation and offset resume.
pub(super) struct SftpWriter {
    file: File,
    path: String,
}

impl SftpWriter {
    pub(super) async fn open(
        sftp: &SftpSession,
        path: &str,
        offset: u64,
        truncate: bool,
    ) -> CoreResult<Self> {
        let mut flags = OpenFlags::CREATE | OpenFlags::WRITE;
        if truncate && offset == 0 {
            flags |= OpenFlags::TRUNCATE;
        }
        let mut file = sftp
            .open_with_flags(path, flags)
            .await
            .map_err(|err| map_sftp_err(path, err))?;
        if offset > 0 {
            file.seek(SeekFrom::Start(offset))
                .await
                .map_err(|err| map_io_err("seek", path, err))?;
        }
        Ok(Self {
            file,
            path: path.to_string(),
        })
    }
}

#[async_trait]
impl RemoteWriter for SftpWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        self.file
            .write_all(data)
            .await
            .map_err(|err| map_io_err("write", &self.path, err))?;
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        self.file
            .flush()
            .await
            .map_err(|err| map_io_err("flush", &self.path, err))?;
        self.file
            .close()
            .await
            .map_err(|err| map_io_err("close", &self.path, err))?;
        Ok(())
    }
}
