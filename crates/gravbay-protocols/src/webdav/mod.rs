//! WebDAV protocol backend powered by `reqwest` and `quick-xml`.

mod client;
mod propfind;
mod reader;

pub use client::WebDavClient;
