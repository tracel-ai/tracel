//! This crate centralizes traits, structures and utilities for handling artifacts.
//!
//! [`ReqwestTransferClient`] moves them over HTTP, speaking the TLS [`HttpTls`]
//! sets up, which other HTTP clients of the SDK share.

mod http_tls;
mod tools;
mod transfer;

pub mod bundle;
pub mod download;
pub mod upload;

pub use http_tls::HttpTls;
pub use tools::validation::normalize_checksum;
pub use transfer::{FileTransferClient, ReqwestTransferClient, TransferError, TransferObserver};
