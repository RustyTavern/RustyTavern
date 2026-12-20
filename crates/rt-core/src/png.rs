// SPDX-License-Identifier: AGPL-3.0-or-later

//! PNG chunk handling for character cards, without decoding pixels.
//!
//! A card PNG is an ordinary image plus text chunks holding the card JSON
//! (`chara` for V1/V2, `ccv3` for V3). `split` removes those chunks and keeps
//! every other byte as it was, so the image part hashes the same whenever only
//! the card text changed. `with_text_chunk` does the reverse for export: a
//! byte copy plus one chunk, no re-encode, so a 30 MB APNG exports in
//! milliseconds and keeps its animation.

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Text chunk keywords that carry card data.
pub const CARD_KEYWORDS: &[&str] = &["chara", "ccv3"];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PngError {
    #[error("not a PNG file (the first bytes do not match the PNG signature)")]
    NotPng,
    #[error("the PNG file is cut off at byte {0}; the download may be incomplete")]
    Truncated(usize),
    #[error("the PNG file has no IHDR chunk at the start")]
    MissingHeader,
    #[error("the PNG file has no IEND chunk; it may be incomplete")]
    MissingEnd,
}

/// How a card text chunk was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    /// `tEXt`: Latin-1 text, which for cards is base64.
    Text,
    /// `zTXt`: zlib-compressed text.
    Compressed,
    /// `iTXt`: international text; `compressed` says whether it is zlib.
    International { compressed: bool },
}

/// A card text chunk taken out of a PNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardChunk {
    pub keyword: String,
    pub kind: TextKind,
    /// The chunk's text bytes, after the keyword and any iTXt headers. For
    /// compressed chunks these are still compressed.
    pub text: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    /// The PNG with card chunks removed. Every other chunk is byte-identical.
    pub image: Vec<u8>,
    /// Card chunks in file order.
    pub cards: Vec<CardChunk>,
    /// True when an `acTL` chunk marks the file as an animated PNG.
    pub animated: bool,
}

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    /// The whole chunk: length, type, data and CRC.
    raw: &'a [u8],
}

fn chunks(png: &[u8]) -> Result<Vec<Chunk<'_>>, PngError> {
    if png.len() < SIGNATURE.len() || &png[..8] != SIGNATURE {
        return Err(PngError::NotPng);
    }
    let mut out = Vec::new();
    let mut pos = 8;
    loop {
        if pos + 8 > png.len() {
            return Err(if pos < png.len() {
                PngError::Truncated(png.len())
            } else if out.is_empty() {
                PngError::MissingHeader
            } else {
                PngError::MissingEnd
            });
        }
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().expect("4 bytes")) as usize;
        let kind: [u8; 4] = png[pos + 4..pos + 8].try_into().expect("4 bytes");
        let end = pos
            .checked_add(12)
            .and_then(|p| p.checked_add(len))
            .ok_or(PngError::Truncated(png.len()))?;
        if end > png.len() {
            return Err(PngError::Truncated(png.len()));
        }
        if out.is_empty() && &kind != b"IHDR" {
            return Err(PngError::MissingHeader);
        }
        out.push(Chunk {
            kind,
            data: &png[pos + 8..pos + 8 + len],
            raw: &png[pos..end],
        });
        pos = end;
        if &kind == b"IEND" {
            // Bytes after IEND are not part of the image and are dropped.
            return Ok(out);
        }
    }
}

fn is_card_keyword(keyword: &[u8]) -> bool {
    CARD_KEYWORDS
        .iter()
        .any(|k| k.as_bytes().eq_ignore_ascii_case(keyword))
}

fn card_chunk(chunk: &Chunk<'_>) -> Option<CardChunk> {
    let nul = chunk.data.iter().position(|&b| b == 0)?;
    let keyword = &chunk.data[..nul];
    if !is_card_keyword(keyword) {
        return None;
    }
    let rest = &chunk.data[nul + 1..];
    let (kind, text) = match &chunk.kind {
        b"tEXt" => (TextKind::Text, rest),
        // Compression method byte, then the compressed stream.
        b"zTXt" => (TextKind::Compressed, rest.get(1..)?),
        b"iTXt" => {
            let compressed = *rest.first()? == 1;
            // Skip compression flag and method, then language tag and
            // translated keyword, each NUL-terminated.
            let after_flags = rest.get(2..)?;
            let lang_end = after_flags.iter().position(|&b| b == 0)?;
            let after_lang = &after_flags[lang_end + 1..];
            let tk_end = after_lang.iter().position(|&b| b == 0)?;
            (
                TextKind::International { compressed },
                &after_lang[tk_end + 1..],
            )
        }
        _ => return None,
    };
    Some(CardChunk {
        keyword: String::from_utf8_lossy(keyword).to_ascii_lowercase(),
        kind,
        text: text.to_vec(),
    })
}

/// Splits a card PNG into the image without card chunks and the card chunks.
pub fn split(png: &[u8]) -> Result<Split, PngError> {
    let chunks = chunks(png)?;
    let mut image = Vec::with_capacity(png.len());
    image.extend_from_slice(SIGNATURE);
    let mut cards = Vec::new();
    let mut animated = false;
    for chunk in &chunks {
        if &chunk.kind == b"acTL" {
            animated = true;
        }
        match card_chunk(chunk) {
            Some(card) => cards.push(card),
            None => image.extend_from_slice(chunk.raw),
        }
    }
    Ok(Split {
        image,
        cards,
        animated,
    })
}

/// Returns `image` with a `tEXt` chunk inserted just before `IEND`. Existing
/// card chunks with the same keyword are removed first so the result never
/// carries two different cards.
pub fn with_text_chunk(image: &[u8], keyword: &str, text: &[u8]) -> Result<Vec<u8>, PngError> {
    let chunks = chunks(image)?;
    let mut data = Vec::with_capacity(keyword.len() + 1 + text.len());
    data.extend_from_slice(keyword.as_bytes());
    data.push(0);
    data.extend_from_slice(text);

    let mut out = Vec::with_capacity(image.len() + data.len() + 12);
    out.extend_from_slice(SIGNATURE);
    for chunk in &chunks {
        if card_chunk(chunk).is_some_and(|c| c.keyword.eq_ignore_ascii_case(keyword)) {
            continue;
        }
        if &chunk.kind == b"IEND" {
            write_chunk(&mut out, b"tEXt", &data);
        }
        out.extend_from_slice(chunk.raw);
    }
    Ok(out)
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finalize().to_be_bytes());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 1x1 PNG built chunk by chunk. Pixel data does not need to be valid
    /// for these tests, only the chunk structure.
    pub(crate) fn tiny_png(extra: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        write_chunk(&mut out, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
        for (kind, data) in extra {
            write_chunk(&mut out, kind, data);
        }
        write_chunk(&mut out, b"IDAT", b"pixels");
        write_chunk(&mut out, b"IEND", &[]);
        out
    }

    fn text(keyword: &str, value: &str) -> Vec<u8> {
        let mut d = keyword.as_bytes().to_vec();
        d.push(0);
        d.extend_from_slice(value.as_bytes());
        d
    }

    #[test]
    fn split_removes_card_chunks_and_keeps_the_rest() {
        let plain = tiny_png(&[(b"tEXt", text("Comment", "hi"))]);
        let card = tiny_png(&[
            (b"tEXt", text("Comment", "hi")),
            (b"tEXt", text("chara", "djI=")),
            (b"tEXt", text("ccv3", "djM=")),
        ]);
        let s = split(&card).unwrap();
        assert_eq!(s.image, plain, "only card chunks may be removed");
        assert_eq!(s.cards.len(), 2);
        assert_eq!(s.cards[0].keyword, "chara");
        assert_eq!(s.cards[0].text, b"djI=");
        assert_eq!(s.cards[1].keyword, "ccv3");
        assert!(!s.animated);
    }

    #[test]
    fn same_art_with_different_text_gives_identical_image_bytes() {
        let a = split(&tiny_png(&[(b"tEXt", text("chara", "AAAA"))])).unwrap();
        let b = split(&tiny_png(&[(b"tEXt", text("chara", "BBBB"))])).unwrap();
        assert_eq!(a.image, b.image);
    }

    #[test]
    fn itxt_and_ztxt_card_chunks_are_recognized() {
        let mut itxt = b"chara\0\0\0en\0\0".to_vec();
        itxt.extend_from_slice(b"djI=");
        let ztxt = b"ccv3\0\0zz".to_vec();
        let s = split(&tiny_png(&[(b"iTXt", itxt), (b"zTXt", ztxt)])).unwrap();
        assert_eq!(
            s.cards[0].kind,
            TextKind::International { compressed: false }
        );
        assert_eq!(s.cards[0].text, b"djI=");
        assert_eq!(s.cards[1].kind, TextKind::Compressed);
        assert_eq!(s.cards[1].text, b"zz");
    }

    #[test]
    fn apng_is_detected_and_frames_are_kept() {
        let png = tiny_png(&[
            (b"acTL", vec![0, 0, 0, 2, 0, 0, 0, 0]),
            (b"fcTL", vec![1; 26]),
        ]);
        let s = split(&png).unwrap();
        assert!(s.animated);
        assert_eq!(s.image, png);
    }

    #[test]
    fn export_round_trips() {
        let image = tiny_png(&[]);
        let card = with_text_chunk(&image, "chara", b"eyJ9").unwrap();
        let s = split(&card).unwrap();
        assert_eq!(s.image, image);
        assert_eq!(s.cards.len(), 1);
        assert_eq!(s.cards[0].text, b"eyJ9");
        // The inserted chunk has a valid CRC.
        let crc_ok = chunks(&card).unwrap().iter().all(|c| {
            let mut h = crc32fast::Hasher::new();
            h.update(&c.kind);
            h.update(c.data);
            c.raw[c.raw.len() - 4..] == h.finalize().to_be_bytes()
        });
        assert!(crc_ok);
    }

    #[test]
    fn export_replaces_an_existing_chunk_with_the_same_keyword() {
        let old = tiny_png(&[(b"tEXt", text("chara", "old"))]);
        let new = with_text_chunk(&old, "chara", b"new").unwrap();
        let s = split(&new).unwrap();
        assert_eq!(s.cards.len(), 1);
        assert_eq!(s.cards[0].text, b"new");
    }

    #[test]
    fn bad_input_is_reported() {
        assert_eq!(split(b"GIF89a").unwrap_err(), PngError::NotPng);
        let png = tiny_png(&[]);
        assert_eq!(
            split(&png[..png.len() - 5]).unwrap_err(),
            PngError::Truncated(png.len() - 5)
        );
        let no_end = &png[..png.len() - 12];
        assert_eq!(split(no_end).unwrap_err(), PngError::MissingEnd);
    }

    #[test]
    fn trailing_bytes_after_iend_are_dropped() {
        let mut png = tiny_png(&[]);
        let clean = png.clone();
        png.extend_from_slice(b"junk");
        assert_eq!(split(&png).unwrap().image, clean);
    }
}
