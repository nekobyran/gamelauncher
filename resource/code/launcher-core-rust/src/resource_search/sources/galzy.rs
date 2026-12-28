//! Galzy Drive OpenList pan endpoint.
//!
//! `list.galzy.moe` is a separate OpenList deployment from the JSON catalogue
//! at `www.galzy.moe`. Its public `/api/fs/search` answers anonymous keyword
//! searches, and the files it returns are resolved by the shared OpenList
//! download path.

use crate::resource_search::context::SearchContext;
use crate::resource_search::sources::common::remote;
use crate::resource_search::sources::openlist_fs::search_fs;
use crate::resource_search::types::{
    SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};

pub const GALZY_DRIVE: SourceDescriptor = remote(
    "community.galzy-drive",
    "galzy-drive",
    "Galzy Drive",
    "violet",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::OpenListFs,
    SourceState::Enabled,
    None,
    "https://list.galzy.moe",
);

pub fn search_galzy_drive(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_fs(
        GALZY_DRIVE,
        "https://list.galzy.moe/api/fs/search",
        "https://list.galzy.moe",
        "/",
        None,
        query,
        context,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn keeps_directory_flags_and_encodes_result_paths() {
        let endpoint = "https://list.galzy.moe/api/fs/search";
        let transport = CannedTransport::new().with_response(
            endpoint,
            HttpResponse {
                status: 200,
                final_url: endpoint.into(),
                content_type: "application/json".into(),
                body: serde_json::json!({
                    "code": 200,
                    "message": "success",
                    "data": {"total": 2, "content": [
                        {"name": "CLANNAD FULL VOICE(汉化)", "parent": "/Galgmae/CLANNAD", "is_dir": true},
                        {"name": "CLANNAD #1.zip", "parent": "/Galgmae/CLANNAD", "is_dir": false}
                    ]}
                })
                .to_string(),
            },
        );
        let config = SearchConfig::default();
        let result = search_galzy_drive("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(result.items.len(), 2, "{result:?}");
        assert_eq!(result.items[0].is_directory, Some(true));
        assert_eq!(result.items[1].is_directory, Some(false));
        assert_eq!(
            result.items[1].url,
            "https://list.galzy.moe/Galgmae/CLANNAD/CLANNAD%20%231.zip"
        );
    }
}
