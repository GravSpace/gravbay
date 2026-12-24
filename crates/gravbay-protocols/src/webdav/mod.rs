//! WebDAV protocol backend powered by `reqwest` and `quick-xml`.

mod client;
mod propfind;

pub use client::WebDavClient;
