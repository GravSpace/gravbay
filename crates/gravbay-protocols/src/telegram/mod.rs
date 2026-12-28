//! Telegram Drive `RemoteFs` backend powered by MTProto (`grammers-client`).
//!
//! Uses a dedicated private channel (`"Gravbay Drive"` by default), megagroup, or
//! Saved Messages with a SQLite snapshot (`gravbay_index.db.gz`), append-only oplog
//! (`gravbay:op:v1`), optional `GBE1` encryption, `gravbay:v1` caption recovery,
//! optional Supergroup Forum Topics mapping, and multi-part > 2 GB split/join.

mod auth;
mod caption;
mod caption_recovery;
mod client;
mod crypto;
mod gravspace;
mod gravspace_crypto;
mod gravspace_db;
mod gravspace_sync;
mod index;
mod index_cache;
mod index_search;
mod index_sql;
#[cfg(test)]
mod index_tests;
mod members;
mod oplog;
mod reader;
mod reader_crypto;
mod snapshot;
mod sync;
mod target;
mod topics;
mod transfer;

pub use auth::{session_file_path, TelegramAuthSession};
pub use client::TelegramClient;
