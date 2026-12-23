//! Stremio-inspired stateless HTTP JSON Addon Protocol for Eidolon.
//!
//! Any user-supplied HTTPS/HTTP server implementing these JSON endpoints can
//! serve catalogs and direct EPUB/CBZ/PDF downloads without embedding any
//! site-specific scrapers or runtimes inside the Kobo binary.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogDescriptor {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddonManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub catalogs: Vec<CatalogDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestCatalogItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub download_url: Option<String>,
}

fn default_format() -> String {
    "EPUB".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogResponse {
    #[serde(default)]
    pub metas: Vec<ManifestCatalogItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadAsset {
    pub filename: String,
    pub format: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadResponse {
    #[serde(default)]
    pub files: Vec<DownloadAsset>,
}

/// Derive the base URL (without trailing `/manifest.json`) for resolving
/// `/catalog/...` and `/download/...` endpoints.
pub fn manifest_base_url(manifest_url: &str) -> String {
    let trimmed = manifest_url.trim().trim_end_matches('/');
    if let Some(prefix) = trimmed.strip_suffix("/manifest.json") {
        prefix.to_string()
    } else {
        trimmed.to_string()
    }
}
