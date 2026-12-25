//! Telegram Drive `RemoteFs` backend powered by MTProto (`grammers-client`).
//!
//! Uses a dedicated private channel (`"Gravbay Drive"` by default) with a pinned
//! JSON manifest (`gravbay_index.json`), `gravbay:v1` caption metadata for disaster
//! recovery, and automatic multi-part split/join for files larger than 2 GB.

mod auth;
mod caption;
mod client;
mod index;
mod transfer;

pub use auth::{session_file_path, TelegramAuthSession};
pub use client::TelegramClient;
