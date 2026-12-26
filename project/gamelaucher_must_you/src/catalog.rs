use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
pub struct ResourceCatalog {
    pub name: String,
    pub categories: Vec<ResourceCategory>,
}

#[derive(Deserialize)]
pub struct ResourceCategory {
    pub id: String,
    pub name: String,
    pub sites: Vec<ResourceSite>,
}

#[derive(Deserialize)]
pub struct ResourceSite {
    pub name: String,
    pub url: String,
    pub requires_login: bool,
    pub requires_shared_password: bool,
    pub duplicate: bool,
}

static CATALOG: OnceLock<ResourceCatalog> = OnceLock::new();

pub fn resource_catalog() -> &'static ResourceCatalog {
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../resource/catalogs/duolan-resource-sources.json"
        ))
        .unwrap_or_else(|error| panic!("invalid bundled resource catalog: {error}"))
    })
}
