// SPDX-License-Identifier: AGPL-3.0-or-later

//! Character cards: import from PNG, APNG, JSON and CHARX (specs V1, V2, V3)
//! and export to PNG.
//!
//! The card JSON is kept as the exact bytes that were imported (SYS-13). It is
//! parsed for reading, but nothing is re-serialized unless the card is edited,
//! and edits keep key order and unknown fields. This avoids the silent changes
//! other frontends made by passing cards through a typed struct.

use std::io::{Cursor, Read};

use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde_json::{Map, Value};

use crate::png::{self, PngError, TextKind};

/// Upper bounds that stop a hostile file from using all memory.
pub const MAX_CARD_JSON: usize = 64 * 1024 * 1024;
pub const MAX_CHARX_TOTAL: u64 = 1024 * 1024 * 1024;
/// Each file is written to disk on its own, so a small archive with very
/// many of them would keep the server busy for hours.
pub const MAX_CHARX_FILES: usize = 20_000;

const B64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

#[derive(Debug, thiserror::Error)]
pub enum CardError {
    #[error(transparent)]
    Png(#[from] PngError),
    #[error("this PNG has no character card in it (no `chara` or `ccv3` text chunk)")]
    NoCardInPng,
    #[error("the card data in this PNG is not valid base64: {0}")]
    BadBase64(String),
    #[error("the card data is compressed in a way that could not be read: {0}")]
    BadCompression(String),
    #[error("the card is not valid JSON: {0}")]
    BadJson(String),
    #[error("the card JSON is not an object with a character in it")]
    NotACard,
    #[error("unknown card spec {0:?}; RustyTavern reads chara_card_v2 and chara_card_v3")]
    UnknownSpec(String),
    #[error("the card is larger than the {0} MB limit")]
    TooLarge(usize),
    #[error("this CHARX file could not be read as a zip archive: {0}")]
    BadCharx(String),
    #[error("this CHARX file has no card.json at its top level")]
    CharxMissingCard,
    #[error("the file type was not recognized; import a PNG, JSON or CHARX card")]
    UnknownFormat,
    #[error("PNG export needs a PNG image, but this character's image is another format")]
    ImageNotPng,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spec {
    /// Flat object with `name`, `description` and friends at the top level.
    V1,
    /// `chara_card_v2`, fields under `data`.
    V2,
    /// `chara_card_v3`, fields under `data`, with assets and more.
    V3,
}

/// A card's JSON: the original bytes plus a parsed view of them.
#[derive(Debug, Clone, PartialEq)]
pub struct CardJson {
    raw: Vec<u8>,
    value: Value,
    spec: Spec,
}

impl CardJson {
    /// Parses card JSON, keeping `raw` as given.
    pub fn parse(raw: Vec<u8>) -> Result<Self, CardError> {
        if raw.len() > MAX_CARD_JSON {
            return Err(CardError::TooLarge(MAX_CARD_JSON / (1024 * 1024)));
        }
        // A UTF-8 BOM is common in hand-saved JSON files; serde_json rejects it.
        let body = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
        let value: Value =
            serde_json::from_slice(body).map_err(|e| CardError::BadJson(e.to_string()))?;
        let spec = detect_spec(&value)?;
        Ok(CardJson { raw, value, spec })
    }

    /// Builds card JSON from an edited value. Key order and unknown fields
    /// are whatever `value` holds, so edit a value taken from `value()`.
    pub fn from_value(value: Value) -> Result<Self, CardError> {
        let spec = detect_spec(&value)?;
        let raw = serde_json::to_vec(&value).map_err(|e| CardError::BadJson(e.to_string()))?;
        Ok(CardJson { raw, value, spec })
    }

    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn spec(&self) -> Spec {
        self.spec
    }

    /// The object holding the character fields: `data` for V2/V3, the top
    /// level for V1.
    pub fn fields(&self) -> &Map<String, Value> {
        let obj = self.value.as_object().expect("checked in detect_spec");
        match self.spec {
            Spec::V1 => obj,
            Spec::V2 | Spec::V3 => obj
                .get("data")
                .and_then(Value::as_object)
                .expect("checked in detect_spec"),
        }
    }

    pub fn str_field(&self, key: &str) -> Option<&str> {
        self.fields().get(key).and_then(Value::as_str)
    }

    pub fn name(&self) -> &str {
        self.str_field("name").unwrap_or_default()
    }

    pub fn creator(&self) -> Option<&str> {
        self.str_field("creator").filter(|s| !s.is_empty())
    }

    /// The greetings that open a chat: the first message, then the alternates.
    /// A group chat also offers the card's `group_only_greetings` (V3), which
    /// a solo chat never shows. Blank ones are left out.
    pub fn greetings(&self, in_group: bool) -> Vec<String> {
        let list = |key: &str| {
            self.fields()
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        };
        self.str_field("first_mes")
            .into_iter()
            .chain(list("alternate_greetings"))
            .chain(list("group_only_greetings").filter(|_| in_group))
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Tags as written in the card. Mapping to canonical tags happens in the
    /// library, never by rewriting the card.
    pub fn tags(&self) -> Vec<&str> {
        self.fields()
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    /// JSON for the `chara` chunk of an exported V3 card, for readers that
    /// only understand V2. Fields V2 does not define stay in place; V2
    /// readers ignore them.
    fn as_v2(&self) -> Vec<u8> {
        match self.spec {
            Spec::V1 | Spec::V2 => self.raw.clone(),
            Spec::V3 => {
                let mut v = self.value.clone();
                let obj = v.as_object_mut().expect("checked in detect_spec");
                obj.insert("spec".into(), "chara_card_v2".into());
                obj.insert("spec_version".into(), "2.0".into());
                serde_json::to_vec(&v).expect("a Value always serializes")
            }
        }
    }
}

fn detect_spec(value: &Value) -> Result<Spec, CardError> {
    let obj = value.as_object().ok_or(CardError::NotACard)?;
    let has_data = obj.get("data").is_some_and(Value::is_object);
    match obj.get("spec").and_then(Value::as_str) {
        Some("chara_card_v3") if has_data => Ok(Spec::V3),
        Some("chara_card_v2") if has_data => Ok(Spec::V2),
        Some("chara_card_v3" | "chara_card_v2") => Err(CardError::NotACard),
        Some(other) => Err(CardError::UnknownSpec(other.to_string())),
        None if obj.get("name").is_some_and(Value::is_string) => Ok(Spec::V1),
        None => Err(CardError::NotACard),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFormat {
    Png,
    Json,
    Charx,
}

/// A file inside a CHARX archive other than `card.json`, kept so importing
/// never drops a creator's assets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharxAsset {
    pub path: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportedCard {
    pub format: SourceFormat,
    /// The avatar. For PNG imports this is the PNG without card chunks; for
    /// CHARX it is the main icon as stored (it may not be a PNG).
    pub image: Option<Vec<u8>>,
    pub animated: bool,
    /// The card itself; for a PNG with both chunks this is the `ccv3` one.
    pub card: CardJson,
    /// The `chara` chunk when the PNG also had `ccv3`, kept so export can
    /// write it back unchanged.
    pub v2_companion: Option<CardJson>,
    pub assets: Vec<CharxAsset>,
}

/// Imports a card file, detecting its format from its first bytes.
pub fn import(bytes: &[u8]) -> Result<ImportedCard, CardError> {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map_or(&[][..], |i| &bytes[i..]);
    if bytes.starts_with(b"\x89PNG") {
        import_png(bytes)
    } else if bytes.starts_with(b"PK\x03\x04") {
        import_charx(bytes)
    } else if start.starts_with(b"{") || bytes.starts_with(b"\xEF\xBB\xBF") {
        Ok(ImportedCard {
            format: SourceFormat::Json,
            image: None,
            animated: false,
            card: CardJson::parse(bytes.to_vec())?,
            v2_companion: None,
            assets: Vec::new(),
        })
    } else {
        Err(CardError::UnknownFormat)
    }
}

pub fn import_png(bytes: &[u8]) -> Result<ImportedCard, CardError> {
    let split = png::split(bytes)?;
    let mut v3 = None;
    let mut v2 = None;
    for chunk in &split.cards {
        let json = decode_chunk(chunk)?;
        // The first chunk of each keyword wins, matching how files with
        // accidental duplicates display elsewhere.
        match chunk.keyword.as_str() {
            "ccv3" if v3.is_none() => v3 = Some(json),
            "chara" if v2.is_none() => v2 = Some(json),
            _ => {}
        }
    }
    let (card, v2_companion) = match (v3, v2) {
        (Some(v3), v2) => (CardJson::parse(v3)?, v2.map(CardJson::parse).transpose()?),
        (None, Some(v2)) => (CardJson::parse(v2)?, None),
        (None, None) => return Err(CardError::NoCardInPng),
    };
    Ok(ImportedCard {
        format: SourceFormat::Png,
        image: Some(split.image),
        animated: split.animated,
        card,
        v2_companion,
        assets: Vec::new(),
    })
}

fn decode_chunk(chunk: &png::CardChunk) -> Result<Vec<u8>, CardError> {
    let text = match chunk.kind {
        TextKind::Text | TextKind::International { compressed: false } => chunk.text.clone(),
        TextKind::Compressed | TextKind::International { compressed: true } => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(&chunk.text[..])
                .take(MAX_CARD_JSON as u64 * 2)
                .read_to_end(&mut out)
                .map_err(|e| CardError::BadCompression(e.to_string()))?;
            out
        }
    };
    let trimmed: Vec<u8> = text
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    // Some tools store the JSON itself rather than base64.
    if trimmed.first() == Some(&b'{') {
        return Ok(text);
    }
    B64.decode(&trimmed)
        .map_err(|e| CardError::BadBase64(e.to_string()))
}

pub fn import_charx(bytes: &[u8]) -> Result<ImportedCard, CardError> {
    let bad = |e: zip::result::ZipError| CardError::BadCharx(e.to_string());
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    // `card.json` is one more.
    if archive.len() > MAX_CHARX_FILES + 1 {
        return Err(CardError::BadCharx(format!(
            "it holds more than {MAX_CHARX_FILES} files"
        )));
    }
    let mut budget = MAX_CHARX_TOTAL;
    let mut card_raw = None;
    let mut assets = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(bad)?;
        if entry.is_dir() {
            continue;
        }
        let path = entry.name().map_err(bad)?.to_string();
        let mut buf = Vec::new();
        (&mut entry)
            .take(budget + 1)
            .read_to_end(&mut buf)
            .map_err(|e| CardError::BadCharx(e.to_string()))?;
        if buf.len() as u64 > budget {
            return Err(CardError::TooLarge(
                (MAX_CHARX_TOTAL / (1024 * 1024)) as usize,
            ));
        }
        budget -= buf.len() as u64;
        if path == "card.json" {
            card_raw = Some(buf);
        } else {
            assets.push(CharxAsset { path, bytes: buf });
        }
    }
    let card = CardJson::parse(card_raw.ok_or(CardError::CharxMissingCard)?)?;
    let image = main_icon_path(&card)
        .and_then(|p| assets.iter().find(|a| a.path == p))
        .map(|a| a.bytes.clone());
    let animated = image
        .as_deref()
        .and_then(|i| png::split(i).ok())
        .is_some_and(|s| s.animated);
    Ok(ImportedCard {
        format: SourceFormat::Charx,
        image,
        animated,
        card,
        v2_companion: None,
        assets,
    })
}

/// Finds the archive path of the card's main icon: the `icon` asset named
/// `main`, or else the first `icon` asset.
fn main_icon_path(card: &CardJson) -> Option<String> {
    let assets = card.fields().get("assets")?.as_array()?;
    let icons: Vec<&Map<String, Value>> = assets
        .iter()
        .filter_map(Value::as_object)
        .filter(|a| a.get("type").and_then(Value::as_str) == Some("icon"))
        .collect();
    let pick = icons
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str) == Some("main"))
        .or(icons.first())?;
    let uri = pick.get("uri")?.as_str()?;
    // The V3 spec spells it "embeded"; accept the correct spelling too.
    uri.strip_prefix("embeded://")
        .or_else(|| uri.strip_prefix("embedded://"))
        .map(str::to_string)
}

/// Writes a card PNG: `image` (a PNG without card chunks) plus the card.
/// V3 cards get both a `ccv3` chunk and a `chara` chunk for V2 readers.
pub fn export_png(
    image: &[u8],
    card: &CardJson,
    v2_companion: Option<&CardJson>,
) -> Result<Vec<u8>, CardError> {
    if !image.starts_with(b"\x89PNG") {
        return Err(CardError::ImageNotPng);
    }
    let chara = match v2_companion {
        Some(c) => c.raw().to_vec(),
        None => card.as_v2(),
    };
    let mut out = png::with_text_chunk(image, "chara", B64.encode(chara).as_bytes())?;
    if card.spec() == Spec::V3 {
        out = png::with_text_chunk(&out, "ccv3", B64.encode(card.raw()).as_bytes())?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::png::tests::tiny_png;

    const V2: &str = r#"{
  "spec": "chara_card_v2",
  "spec_version": "2.0",
  "data": {"name": "Ada", "zeta": 1, "alpha": 2, "creator": "me", "tags": ["a", "b"],
           "extensions": {"botbooru": {"post_id": 7}, "unknown_tool": {"x": 1.0}}},
  "top_level_unknown": true
}"#;

    const V3: &str = r#"{"spec":"chara_card_v3","spec_version":"3.0","data":{"name":"Bea","creator":"","tags":[],
      "assets":[{"type":"icon","uri":"embeded://assets/icon/images/main.png","name":"main","ext":"png"},
                {"type":"emotion","uri":"embeded://assets/emotion/happy.png","name":"happy","ext":"png"}]}}"#;

    fn text_chunk(keyword: &str, value: &[u8]) -> Vec<u8> {
        let mut d = keyword.as_bytes().to_vec();
        d.push(0);
        d.extend_from_slice(value);
        d
    }

    fn card_png(chunks: &[(&str, &str)]) -> Vec<u8> {
        let extra: Vec<(&[u8; 4], Vec<u8>)> = chunks
            .iter()
            .map(|(k, json)| (b"tEXt", text_chunk(k, B64.encode(json).as_bytes())))
            .collect();
        tiny_png(&extra)
    }

    #[test]
    fn spec_detection() {
        assert_eq!(CardJson::parse(V2.into()).unwrap().spec(), Spec::V2);
        assert_eq!(CardJson::parse(V3.into()).unwrap().spec(), Spec::V3);
        let v1 = CardJson::parse(br#"{"name":"Old","description":"d"}"#.to_vec()).unwrap();
        assert_eq!(v1.spec(), Spec::V1);
        assert_eq!(v1.name(), "Old");
        assert!(matches!(
            CardJson::parse(br#"{"spec":"chara_card_v9","data":{}}"#.to_vec()),
            Err(CardError::UnknownSpec(_))
        ));
        assert!(matches!(
            CardJson::parse(b"[1,2]".to_vec()),
            Err(CardError::NotACard)
        ));
    }

    #[test]
    fn accessors_read_v2_data() {
        let c = CardJson::parse(V2.into()).unwrap();
        assert_eq!(c.name(), "Ada");
        assert_eq!(c.creator(), Some("me"));
        assert_eq!(c.tags(), vec!["a", "b"]);
        let v3 = CardJson::parse(V3.into()).unwrap();
        assert_eq!(v3.creator(), None);
    }

    #[test]
    fn png_import_keeps_json_bytes_exactly() {
        let imported = import(&card_png(&[("chara", V2)])).unwrap();
        assert_eq!(imported.format, SourceFormat::Png);
        assert_eq!(imported.card.raw(), V2.as_bytes());
        assert_eq!(imported.image.unwrap(), tiny_png(&[]));
    }

    #[test]
    fn ccv3_wins_and_chara_is_kept_as_companion() {
        let imported = import(&card_png(&[("chara", V2), ("ccv3", V3)])).unwrap();
        assert_eq!(imported.card.spec(), Spec::V3);
        assert_eq!(imported.card.name(), "Bea");
        assert_eq!(imported.v2_companion.unwrap().raw(), V2.as_bytes());
    }

    #[test]
    fn png_without_card_is_reported() {
        assert!(matches!(
            import(&tiny_png(&[])),
            Err(CardError::NoCardInPng)
        ));
    }

    #[test]
    fn compressed_and_raw_json_chunks_are_read() {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(B64.encode(V2).as_bytes()).unwrap();
        let mut ztxt = b"chara\0\0".to_vec();
        ztxt.extend(z.finish().unwrap());
        let imported = import(&tiny_png(&[(b"zTXt", ztxt)])).unwrap();
        assert_eq!(imported.card.raw(), V2.as_bytes());

        let mut itxt = b"chara\0\0\0\0\0".to_vec();
        itxt.extend_from_slice(V2.as_bytes());
        let imported = import(&tiny_png(&[(b"iTXt", itxt)])).unwrap();
        assert_eq!(imported.card.raw(), V2.as_bytes());
    }

    #[test]
    fn unpadded_base64_is_accepted() {
        let encoded = B64.encode(V2);
        let trimmed = encoded.trim_end_matches('=');
        let png = tiny_png(&[(b"tEXt", text_chunk("chara", trimmed.as_bytes()))]);
        assert_eq!(import(&png).unwrap().card.raw(), V2.as_bytes());
    }

    #[test]
    fn json_import_with_bom() {
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(V2.as_bytes());
        let imported = import(&bytes).unwrap();
        assert_eq!(imported.format, SourceFormat::Json);
        assert_eq!(imported.card.raw(), &bytes[..]);
        assert_eq!(imported.card.name(), "Ada");
    }

    #[test]
    fn export_then_import_is_byte_identical() {
        let original = import(&card_png(&[("chara", V2)])).unwrap();
        let exported = export_png(original.image.as_ref().unwrap(), &original.card, None).unwrap();
        let again = import(&exported).unwrap();
        assert_eq!(again.card.raw(), V2.as_bytes());
        assert_eq!(again.image, original.image);
    }

    #[test]
    fn v3_export_writes_both_chunks() {
        let card = CardJson::parse(V3.into()).unwrap();
        let exported = export_png(&tiny_png(&[]), &card, None).unwrap();
        let split = png::split(&exported).unwrap();
        let keywords: Vec<&str> = split.cards.iter().map(|c| c.keyword.as_str()).collect();
        assert_eq!(keywords, vec!["chara", "ccv3"]);
        let again = import(&exported).unwrap();
        assert_eq!(again.card.raw(), V3.as_bytes());
        let v2 = again.v2_companion.unwrap();
        assert_eq!(v2.spec(), Spec::V2);
        assert_eq!(v2.name(), "Bea");
    }

    #[test]
    fn v3_export_keeps_an_original_companion() {
        let original = import(&card_png(&[("chara", V2), ("ccv3", V3)])).unwrap();
        let exported = export_png(
            original.image.as_ref().unwrap(),
            &original.card,
            original.v2_companion.as_ref(),
        )
        .unwrap();
        let again = import(&exported).unwrap();
        assert_eq!(again.v2_companion.unwrap().raw(), V2.as_bytes());
        assert_eq!(again.card.raw(), V3.as_bytes());
    }

    #[test]
    fn edits_keep_key_order_unknown_fields_and_numbers() {
        let card = CardJson::parse(V2.into()).unwrap();
        let mut value = card.value().clone();
        value["data"]["name"] = "Ada Lovelace".into();
        let edited = CardJson::from_value(value).unwrap();
        let text = String::from_utf8(edited.raw().to_vec()).unwrap();
        assert!(text.find("\"zeta\"").unwrap() < text.find("\"alpha\"").unwrap());
        assert!(text.contains("\"top_level_unknown\":true"));
        assert!(text.contains("\"unknown_tool\":{\"x\":1.0}"), "{text}");
        assert!(text.contains("\"post_id\":7"));
        assert_eq!(edited.name(), "Ada Lovelace");
    }

    fn charx(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn charx_import_finds_icon_and_keeps_assets() {
        let icon = tiny_png(&[]);
        let file = charx(&[
            ("card.json", V3.as_bytes()),
            ("assets/icon/images/main.png", &icon),
            ("assets/emotion/happy.png", b"happy"),
        ]);
        let imported = import(&file).unwrap();
        assert_eq!(imported.format, SourceFormat::Charx);
        assert_eq!(imported.card.raw(), V3.as_bytes());
        assert_eq!(imported.image.unwrap(), icon);
        assert_eq!(imported.assets.len(), 2);
    }

    #[test]
    fn a_charx_with_too_many_files_is_refused() {
        let names: Vec<String> = (0..=MAX_CHARX_FILES).map(|n| format!("{n}.txt")).collect();
        let mut files: Vec<(&str, &[u8])> = vec![("card.json", V3.as_bytes())];
        files.extend(names.iter().map(|n| (n.as_str(), &b""[..])));
        assert!(matches!(
            import(&charx(&files)),
            Err(CardError::BadCharx(_))
        ));
    }

    #[test]
    fn charx_without_card_is_reported() {
        let file = charx(&[("readme.txt", b"hi")]);
        assert!(matches!(import(&file), Err(CardError::CharxMissingCard)));
    }

    #[test]
    fn unknown_files_are_rejected() {
        assert!(matches!(import(b"GIF89a"), Err(CardError::UnknownFormat)));
    }

    #[test]
    fn export_refuses_non_png_images() {
        let card = CardJson::parse(V2.into()).unwrap();
        assert!(matches!(
            export_png(b"RIFF....WEBP", &card, None),
            Err(CardError::ImageNotPng)
        ));
    }
}
