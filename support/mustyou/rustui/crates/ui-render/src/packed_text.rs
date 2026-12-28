//! Parley requests ICU4X dictionaries as typed, borrowed data on each layout.
//! Keep the decompressed CJK trie once per process, never per text run.
use icu_collections::{char16trie::Char16Trie, codepointinvlist::CodePointInversionList};
use icu_provider::baked::zerotrie::ZeroTrieSimpleAscii;
use icu_provider::prelude::*;
use icu_segmenter::provider::{
    DictionaryBreakData, SegmenterDictionaryAutoV2, SegmenterDictionaryExtendedV2,
};
#[cfg(packed_text)]
use std::sync::LazyLock;
use std::sync::OnceLock;
use zerovec::ZeroVec;

#[cfg(all(packed_text, not(shared_web_text)))]
pub(crate) fn unpack(bytes: &[u8]) -> Vec<u8> {
    let (size, compressed) = bytes.split_at(4);
    let len = u32::from_le_bytes(size.try_into().unwrap()) as usize;
    let mut data = vec![0; len];
    let written = miniz_oxide::inflate::decompress_slice_iter_to_slice(
        &mut data,
        std::iter::once(compressed),
        false,
        true,
    )
    .expect("invalid built-in text resource");
    assert_eq!(written, len);
    data
}

#[cfg(packed_text)]
macro_rules! dictionary_bytes {
    ($name:literal, $slot:expr) => {{
        #[cfg(shared_web_text)]
        {
            let len = include!(concat!(env!("OUT_DIR"), "/", $name, ".len"));
            crate::web_dictionary::read($slot, len).map_err(|err| {
                DataError::custom(concat!("Cannot load shared ", $name)).with_display_context(&err)
            })
        }
        #[cfg(not(shared_web_text))]
        {
            Ok(unpack(include_bytes!(concat!(env!("OUT_DIR"), "/", $name))))
        }
    }};
}

// Get the bytes first. A Web request can miss on one frame and succeed on
// the next, whereas the typed view of installed bytes is stable forever.
macro_rules! dictionary_data {
    ($id:literal, $slot:expr, $marker:ty, $req:expr) => {{
        #[cfg(web_text_assets)]
        {
            let Some(bytes) = crate::web_text::request($slot) else {
                return Err(DataErrorKind::IdentifierNotFound.with_req(<$marker>::INFO, $req));
            };
            bytes
        }
        #[cfg(packed_text)]
        {
            static BYTES: LazyLock<Result<Vec<u8>, DataError>> =
                LazyLock::new(|| dictionary_bytes!($id, $slot));
            BYTES.as_ref().map_err(|e| *e)?.as_slice()
        }
    }};
}

// The provider type determines the two Parley vtable entries. A read-only
// layout must not retain the CJ lookup's data through a runtime-only flag.
#[cfg(any(test, web_text_assets))]
pub(crate) type Dictionaries = ScriptDictionaries<true>;

pub(crate) struct ScriptDictionaries<const WORDS: bool> {
    word_selection: bool,
    scripts: u8,
}

impl<const WORDS: bool> DataProvider<SegmenterDictionaryAutoV2> for ScriptDictionaries<WORDS> {
    fn load(&self, req: DataRequest) -> Result<DataResponse<SegmenterDictionaryAutoV2>, DataError> {
        // UAX #14 line breaks do not use the CJ word dictionary. Only the
        // selectable layout consumes these word boundaries. Keep all four
        // Southeast Asian dictionaries active for both paint and selection.
        if !WORDS || !self.word_selection || req.id.marker_attributes.as_str() != "cjdict" {
            return Err(
                DataErrorKind::IdentifierNotFound.with_req(SegmenterDictionaryAutoV2::INFO, req)
            );
        }
        let bytes = dictionary_data!("cjdict", 0, SegmenterDictionaryAutoV2, req);
        static DICT: OnceLock<Result<DictionaryBreakData<'static>, DataError>> = OnceLock::new();
        let data = DICT.get_or_init(|| {
            let data = ZeroVec::parse_bytes(bytes)
                .map_err(|_| DataError::custom("Invalid ICU4X dictionary units"))?;
            Ok(DictionaryBreakData::Char16Trie(Char16Trie::new(data)))
        });
        Ok(DataResponse {
            metadata: Default::default(),
            payload: DataPayload::from_static_ref(data.as_ref().map_err(|e| *e)?),
        })
    }
}

impl<const WORDS: bool> ScriptDictionaries<WORDS> {
    #[cfg(web_text_assets)]
    pub(crate) fn resource_mask(&self) -> u8 {
        ((self.scripts & 15) << 1) | u8::from(self.word_selection)
    }

    pub(crate) fn for_text(text: &str, word_selection: bool) -> Self {
        let mut scripts = 0;
        // Supersets of the Southeast Asian blocks used by ICU4X 2.4's
        // complex-script iterator. Never defer a dictionary needed to wrap.
        for ch in text.chars() {
            scripts |= match ch as u32 {
                0x0e00..=0x0e7f => 1,
                0x0e80..=0x0eff => 2,
                0x1000..=0x109f | 0xa9e0..=0xa9ff | 0xaa60..=0xaa7f => 4,
                0x1780..=0x17ff => 8,
                // Superset of ICU4X 2.4's ChineseOrJapanese script ranges.
                0x2e80..=0x30ff
                | 0x3400..=0x9fff
                | 0xf900..=0xfaff
                | 0x16fe0..=0x16fff
                | 0x1b000..=0x1b16f
                | 0x1f200
                | 0x20000..=0x3ffff => 16,
                _ => 0,
            };
        }
        Self {
            word_selection: word_selection && scripts & 16 != 0,
            scripts,
        }
    }
}

impl<const WORDS: bool> DataProvider<SegmenterDictionaryExtendedV2> for ScriptDictionaries<WORDS> {
    fn load(
        &self,
        req: DataRequest,
    ) -> Result<DataResponse<SegmenterDictionaryExtendedV2>, DataError> {
        macro_rules! dictionary {
            ($id:literal, $slot:expr) => {{
                let bytes = dictionary_data!($id, $slot, SegmenterDictionaryExtendedV2, req);
                static DICT: OnceLock<Result<DictionaryBreakData<'static>, DataError>> =
                    OnceLock::new();
                let data = DICT.get_or_init(|| {
                    let boundaries = include!(concat!(env!("OUT_DIR"), "/", $id, ".rs"));
                    let alphabet =
                        CodePointInversionList::try_from_u32_inversion_list_slice(boundaries)
                            .expect("ICU4X alphabet must be a valid inversion list");
                    let store = ZeroVec::parse_bytes(bytes)
                        .map_err(|_| DataError::custom("Invalid ICU4X trie"))?;
                    Ok(DictionaryBreakData::ZeroTrie {
                        alphabet,
                        trie: ZeroTrieSimpleAscii::from_store(store),
                    })
                });
                data.as_ref().map_err(|e| *e)?
            }};
        }
        let data = match req.id.marker_attributes.as_str() {
            "thaidict" if self.scripts & 1 != 0 => dictionary!("thaidict", 1),
            "laodict" if self.scripts & 2 != 0 => dictionary!("laodict", 2),
            "burmesedict" if self.scripts & 4 != 0 => dictionary!("burmesedict", 3),
            "khmerdict" if self.scripts & 8 != 0 => dictionary!("khmerdict", 4),
            _ => {
                return Err(DataErrorKind::IdentifierNotFound
                    .with_req(SegmenterDictionaryExtendedV2::INFO, req));
            }
        };
        Ok(DataResponse {
            metadata: Default::default(),
            payload: DataPayload::from_static_ref(data),
        })
    }
}
