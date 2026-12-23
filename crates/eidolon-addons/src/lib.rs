//! Protocol-driven Catalog & Addon Engine for Eidolon:
//! - Standard **OPDS 1.2** Atom XML feeds (Standard Ebooks, Project Gutenberg,
//!   Calibre-Web, Komga, Kavita, etc.)
//! - **Eidolon Addon Protocol** (Stremio-inspired stateless HTTP JSON manifests)
//! - Clean streaming downloader into `/mnt/onboard/Downloads/Eidolon/`

pub mod client;
pub mod manifest;
pub mod opds;
pub mod registry;

pub use client::{
    download_asset, fetch_provider_catalog, fetch_provider_catalog_with_query, fetch_sub_catalog,
    CatalogBrowseResult,
};
pub use manifest::{AddonManifest, CatalogDescriptor, DownloadAsset, ManifestCatalogItem};
pub use opds::{parse_opds_feed, OpdsEntry, OpdsFeed};
pub use registry::{AddonKind, AddonProvider, AddonRegistry};

use serde::{Deserialize, Serialize};

/// Unified catalog entry displayed in Eidolon's Addons Browser regardless of
/// whether the upstream source is OPDS 1.2 XML or a Stremio-style JSON addon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: String,
    pub title: String,
    pub author: String,
    pub format: String,
    pub summary: String,
    pub download_url: Option<String>,
    pub nav_url: Option<String>,
}
