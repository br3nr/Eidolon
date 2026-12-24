//! Persistent JSON registry of user-configured OPDS & Stremio-style Addon providers.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddonKind {
    Opds,
    Manifest,
}

impl AddonKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Opds => "OPDS 1.2",
            Self::Manifest => "MANIFEST",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddonProvider {
    pub id: String,
    pub name: String,
    pub kind: AddonKind,
    pub url: String,
    pub description: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonRegistry {
    pub providers: Vec<AddonProvider>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Default for AddonRegistry {
    fn default() -> Self {
        Self {
            providers: vec![
                AddonProvider {
                    id: "standard-ebooks".to_string(),
                    name: "Standard Ebooks".to_string(),
                    kind: AddonKind::Opds,
                    url: "https://standardebooks.org/feeds/opds/new-releases".to_string(),
                    description: "Free, carefully typeset public-domain EPUB editions.".to_string(),
                    enabled: true,
                },
                AddonProvider {
                    id: "project-gutenberg".to_string(),
                    name: "Project Gutenberg (OPDS)".to_string(),
                    kind: AddonKind::Opds,
                    url: "https://m.gutenberg.org/ebooks/search.opds/?sort_order=downloads".to_string(),
                    description: "70,000+ open public-domain ebooks via OPDS.".to_string(),
                    enabled: true,
                },
                AddonProvider {
                    id: "local-manifest-example".to_string(),
                    name: "Self-Hosted Eidolon Addon".to_string(),
                    kind: AddonKind::Manifest,
                    url: "http://192.168.1.10:8080/manifest.json".to_string(),
                    description: "Edit addons.json to point at your own Komga/Kavita/indie manifest.json bridge.".to_string(),
                    enabled: false,
                },
            ],
            path: None,
        }
    }
}

impl AddonRegistry {
    pub fn load_or_init(path: &Path) -> Result<Self> {
        if path.exists() {
            let text = fs::read_to_string(path)?;
            let mut reg: Self = serde_json::from_str(&text)?;
            reg.path = Some(path.to_path_buf());
            Ok(reg)
        } else {
            let reg = Self {
                path: Some(path.to_path_buf()),
                ..Self::default()
            };
            reg.save()?;
            Ok(reg)
        }
    }

    pub fn save(&self) -> Result<()> {
        if let Some(ref path) = self.path {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let json = serde_json::to_string_pretty(self)?;
            fs::write(path, json)?;
        }
        Ok(())
    }

    pub fn add_provider(&mut self, provider: AddonProvider) -> Result<()> {
        self.providers.push(provider);
        self.save()
    }
}
