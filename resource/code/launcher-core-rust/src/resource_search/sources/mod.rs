//! Registry of every search source, mirroring the upstream `SearchGal` module
//! list one to one.

pub mod archive_games;
pub mod cngal;
pub mod common;
pub mod community_catalogs;
pub mod community_indexes;
pub mod community_wordpress;
pub(super) mod dao_he_download;
pub mod duolan;
mod duolan_catalogs;
pub mod dynamic;
pub mod freem;
pub mod galzy;
pub mod gamebanana;
pub mod gamejolt;
pub mod html_regex;
pub mod itch;
pub mod json_api;
pub(super) mod koyso_download;
pub(super) mod kungal_download;
pub(super) mod liang_zi_download;
pub mod novelgame;
mod openlist_cache;
pub mod openlist_fs;
mod openlist_index;
pub mod searchgal_aggregate;
pub mod static_index;
pub mod vector_freeware;
pub mod wordpress;
mod xinhuan;
pub mod xml_index;
pub(super) mod yue_yao_download;
pub(super) mod zi_yuan_download;

use crate::resource_search::context::SearchContext;
use crate::resource_search::types::{SourceDescriptor, SourceSearchResult};

pub use dynamic::{
    dynamic_sources, register as register_dynamic_source, DynamicSearchFn, DynamicSource,
    DynamicSourceDescriptor,
};

pub type SearchFn = fn(&str, &SearchContext<'_>) -> SourceSearchResult;

pub struct SourceEntry {
    pub descriptor: SourceDescriptor,
    pub search: SearchFn,
}

/// Every remote source of `Moe-Sakura/SearchGal`, in upstream registration
/// order: `src/platforms/gal/index.ts` first, then `src/platforms/patch/index.ts`.
/// The final two entries are the opt-in SearchGal aggregate endpoints; they are
/// listed for explicit selection but skipped by the default sweep.
pub fn remote_sources() -> Vec<SourceEntry> {
    use crate::resource_search::sources::{
        community_wordpress as community, html_regex as html, json_api as json, openlist_fs as fs,
        static_index as index, wordpress as wp, xml_index as xml,
    };

    vec![
        SourceEntry {
            descriptor: html::ACG_YINGYINGGUAI,
            search: html::search_acg_yingyingguai,
        },
        SourceEntry {
            descriptor: html::BI_AN_XING_LU,
            search: html::search_bi_an_xing_lu,
        },
        SourceEntry {
            descriptor: json::CHARLOTTE,
            search: json::search_charlotte,
        },
        SourceEntry {
            descriptor: json::DAO_HE_GAL,
            search: json::search_dao_he_gal,
        },
        SourceEntry {
            descriptor: json::FUFU_ACG,
            search: json::search_fufu_acg,
        },
        SourceEntry {
            descriptor: html::GGBASES,
            search: html::search_ggbases,
        },
        SourceEntry {
            descriptor: json::GAL_TU_SHU_GUAN,
            search: json::search_gal_tu_shu_guan,
        },
        SourceEntry {
            descriptor: html::GALGAMEX,
            search: html::search_galgamex,
        },
        SourceEntry {
            descriptor: json::JI_MENG_ACG,
            search: json::search_ji_meng_acg,
        },
        SourceEntry {
            descriptor: json::JIU_LI_ACG,
            search: json::search_jiu_li_acg,
        },
        SourceEntry {
            descriptor: json::KISU_GAL,
            search: json::search_kisu_gal,
        },
        SourceEntry {
            descriptor: html::KOYSO,
            search: html::search_koyso,
        },
        SourceEntry {
            descriptor: json::KUN_GALGAME,
            search: json::search_kun_galgame,
        },
        SourceEntry {
            descriptor: xml::LI_SI_TAN_ACG,
            search: xml::search_li_si_tan_acg,
        },
        SourceEntry {
            descriptor: wp::LIANG_ZI_ACG,
            search: wp::search_liang_zi_acg,
        },
        SourceEntry {
            descriptor: fs::MAO_MAO_WANGPAN,
            search: fs::search_mao_mao_wangpan,
        },
        SourceEntry {
            descriptor: html::MIAO_YUAN_LINGYU,
            search: html::search_miao_yuan_lingyu,
        },
        SourceEntry {
            descriptor: json::NYSOURE,
            search: json::search_nysoure,
        },
        SourceEntry {
            descriptor: json::QING_JI_ACG,
            search: json::search_qing_ji_acg,
        },
        SourceEntry {
            descriptor: html::SAKUGAL,
            search: html::search_sakugal,
        },
        SourceEntry {
            descriptor: html::SHEN_SHI_TIANTANG,
            search: html::search_shen_shi_tiantang,
        },
        // TianYou now exposes a public WordPress search API; the JSON adapter
        // replaces the older HTML page parser for the same host.
        SourceEntry {
            descriptor: community::TIANGAL,
            search: community::search_tiangal,
        },
        SourceEntry {
            descriptor: json::TOUCHGAL,
            search: json::search_touchgal,
        },
        SourceEntry {
            descriptor: index::VNS,
            search: index::search_vns,
        },
        SourceEntry {
            descriptor: json::VIKA_ACG,
            search: json::search_vika_acg,
        },
        SourceEntry {
            descriptor: fs::WEI_ZHI_YUNPAN,
            search: fs::search_wei_zhi_yunpan,
        },
        SourceEntry {
            descriptor: xml::YING_ZHI_GUANG,
            search: xml::search_ying_zhi_guang,
        },
        SourceEntry {
            descriptor: html::YOU_YU_DELOLI,
            search: html::search_you_yu_deloli,
        },
        SourceEntry {
            descriptor: xml::YUE_YAO,
            search: xml::search_yue_yao,
        },
        SourceEntry {
            descriptor: fs::ZERO_FIVE,
            search: fs::search_zero_five,
        },
        SourceEntry {
            descriptor: html::ZHEN_HONG_XIAOZHAN,
            search: html::search_zhen_hong_xiaozhan,
        },
        SourceEntry {
            descriptor: json::ZI_LING_MIAOMIAOWU,
            search: json::search_zi_ling_miaomiaowu,
        },
        SourceEntry {
            descriptor: json::ZI_YUAN_SHE,
            search: json::search_zi_yuan_she,
        },
        SourceEntry {
            descriptor: wp::XXACG,
            search: wp::search_xxacg,
        },
        SourceEntry {
            descriptor: json::KUN_GALGAME_BUDING,
            search: json::search_kun_galgame_buding,
        },
        SourceEntry {
            descriptor: html::TWO_DFAN,
            search: html::search_two_dfan,
        },
        // Independent free-game sources that are not part of the upstream
        // SearchGal module list but expose anonymous search plus a stable
        // detail or file URL.
        SourceEntry {
            descriptor: vector_freeware::VECTOR_FREEWARE,
            search: vector_freeware::search_vector_freeware,
        },
        SourceEntry {
            descriptor: freem::FREEM,
            search: freem::search_freem,
        },
        SourceEntry {
            descriptor: itch::ITCH_IO,
            search: itch::search_itch,
        },
        SourceEntry {
            descriptor: gamejolt::GAMEJOLT,
            search: gamejolt::search_gamejolt,
        },
        SourceEntry {
            descriptor: cngal::CNGAL,
            search: cngal::search_cngal,
        },
        SourceEntry {
            descriptor: community::HMGAL,
            search: community::search_hmgal,
        },
        SourceEntry {
            descriptor: community::YXGGAL,
            search: community::search_yxggal,
        },
        SourceEntry {
            descriptor: community::GDQS,
            search: community::search_gdqs,
        },
        SourceEntry {
            descriptor: community::XIAZAI_91,
            search: community::search_91xiazai,
        },
        SourceEntry {
            descriptor: community::DIAMIU,
            search: community::search_diamiu,
        },
        SourceEntry {
            descriptor: community::DDACG,
            search: community::search_ddacg,
        },
        SourceEntry {
            descriptor: community::DFACG,
            search: community::search_dfacg,
        },
        SourceEntry {
            descriptor: community::HGAMEFREE,
            search: community::search_hgamefree,
        },
        SourceEntry {
            descriptor: community::ACGKNOW,
            search: community::search_acgknow,
        },
        SourceEntry {
            descriptor: community::ILLE13,
            search: community::search_ille13,
        },
        SourceEntry {
            descriptor: community::OTOMI_GAMES,
            search: community::search_otomi_games,
        },
        SourceEntry {
            descriptor: community::LETAOKE,
            search: community::search_letaoke,
        },
        SourceEntry {
            descriptor: community::XBGAME,
            search: community::search_xbgame,
        },
        SourceEntry {
            descriptor: community::FAPFORFUN,
            search: community::search_fapforfun,
        },
        SourceEntry {
            descriptor: community::GALGAME_WIKI,
            search: community::search_galgame_wiki,
        },
        SourceEntry {
            descriptor: community_catalogs::GALGAMEBOX,
            search: community_catalogs::search_galgamebox,
        },
        SourceEntry {
            descriptor: community_catalogs::GALGAME_ZONE,
            search: community_catalogs::search_galgame_zone,
        },
        SourceEntry {
            descriptor: community_catalogs::HIKARINAGI,
            search: community_catalogs::search_hikarinagi,
        },
        SourceEntry {
            descriptor: community_catalogs::YOUYING,
            search: community_catalogs::search_youying,
        },
        SourceEntry {
            descriptor: community_indexes::STEAMDOWNLOAD,
            search: community_indexes::search_steamdownload,
        },
        SourceEntry {
            descriptor: community_indexes::SUKEBEI_GAMES,
            search: community_indexes::search_sukebei_games,
        },
        SourceEntry {
            descriptor: community_indexes::YOHE,
            search: community_indexes::search_yohe,
        },
        SourceEntry {
            descriptor: gamebanana::GAMEBANANA,
            search: gamebanana::search_gamebanana,
        },
        SourceEntry {
            descriptor: archive_games::ARCHIVE_GAMES,
            search: archive_games::search_archive_games,
        },
        SourceEntry {
            descriptor: galzy::GALZY_DRIVE,
            search: galzy::search_galzy_drive,
        },
        SourceEntry {
            descriptor: novelgame::NOVELGAME,
            search: novelgame::search_novelgame,
        },
        SourceEntry {
            descriptor: searchgal_aggregate::SEARCHGAL_AGGREGATE,
            search: searchgal_aggregate::search_aggregate,
        },
        SourceEntry {
            descriptor: searchgal_aggregate::SEARCHGAL_AGGREGATE_MIRROR,
            search: searchgal_aggregate::search_aggregate_mirror,
        },
    ]
}

pub fn find(id: &str) -> Option<SourceEntry> {
    remote_sources()
        .into_iter()
        .find(|entry| entry.descriptor.id == id)
}
