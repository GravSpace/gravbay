//! Amazon S3 and S3-compatible protocol backend powered by `aws-sdk-s3`.

mod acl;
mod client;
mod error;
mod keys;
mod multipart;
mod ops;
mod reader;

pub use client::S3Client;
