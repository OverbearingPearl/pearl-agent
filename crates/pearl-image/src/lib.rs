//! image --- multimodal evidence as a row-held reference and a wire-ready part.
//!
//! An image is not a character. It has no caret, no undo state in a text
//! buffer, and no meaning in a `carry` page. PEARL keeps the reference on the
//! row and the bytes only for the request that needs them. The two shapes are
//! defined here so no other crate has to invent one:
//!
//! - [`ImageRef`] is the fact a row, a log and a report can keep;
//! - [`ImagePart`] is what goes out on the wire, beside the text.
//!
//! This crate knows nothing about terminals, providers or queues.

use std::hash::{DefaultHasher, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::GenericImageView;
use serde::{Deserialize, Serialize};

/// How many pictures one row may carry. A row is a unit of work, not a photo
/// album; a larger allowance turns the request into a gallery no model can
/// read carefully.
pub const MAX_PER_ROW: usize = 4;
/// Ten megabytes of source bytes per row, before a request is built. This is a
/// human's guard, not a provider's limit.
pub const MAX_BYTES_PER_ROW: usize = 10 * 1024 * 1024;

/// The image types a screenshot or a file paste can produce. Anything else is
/// refused at the edge rather than sent to an endpoint that cannot read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ImageMime {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/webp")]
    WebP,
    #[serde(rename = "image/gif")]
    Gif,
}

impl ImageMime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::WebP => "image/webp",
            Self::Gif => "image/gif",
        }
    }

    /// The picture types PEARL accepts from a path. A path with no extension
    /// is not a picture, even when its bytes happen to be one: the human
    /// pasted a path, not an opaque blob.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::WebP),
            "gif" => Some(Self::Gif),
            _ => None,
        }
    }
}

/// What a row keeps. The bytes are not here: a fold keeps references, and a
/// log that held every picture would be a second, unbillable store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ImageRef {
    /// The name the human sees beside the picture, shared by the text and
    /// the request so `图1` names exactly one part.
    pub label: String,
    pub name: String,
    pub path: PathBuf,
    pub mime: ImageMime,
    pub size: u64,
    /// A content fingerprint, so a resumed log can tell whether the file it
    /// finds is still the picture the row was sent.
    pub fingerprint: u128,
    /// A conservative pre-flight estimate. Never billed: the endpoint's own
    /// `usage` is the invoice. Used only to decide when to fold.
    pub tokens: u32,
}

impl ImageRef {
    /// Take a reference from bytes that are about to be attached to a row.
    pub fn new(label: impl Into<String>, path: impl Into<PathBuf>, bytes: &[u8]) -> Option<Self> {
        let path = path.into();
        let mime = ImageMime::from_path(&path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let (width, height) = if mime == ImageMime::Png {
            png_size(bytes)
        } else {
            (None, None)
        };
        Some(Self {
            label: label.into(),
            name,
            path,
            mime,
            size: bytes.len() as u64,
            fingerprint: fingerprint(bytes),
            tokens: estimate_tokens(bytes, width, height),
        })
    }

    /// Whether the file on disk is still the picture this reference names.
    /// A changed file is a refusal, not a different picture quietly sent in
    /// its place.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        self.size == bytes.len() as u64 && self.fingerprint == fingerprint(bytes)
    }
}

/// The wire shape of one picture. Text and parts travel together; a part with
/// no label is a picture the model cannot be asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImagePart {
    pub label: String,
    pub mime: ImageMime,
    pub bytes: Vec<u8>,
}

impl ImagePart {
    pub fn new(label: impl Into<String>, mime: ImageMime, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            label: label.into(),
            mime,
            bytes: bytes.into(),
        }
    }

    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime.as_str(), base64(&self.bytes))
    }
}

/// A picture brought back inside a row's byte guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FittedImage {
    /// PNG bytes, whatever the source format was. One wire shape keeps the
    /// row's MIME and the scratch file honest.
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Make an oversized picture fit `max_bytes` by shrinking it, rather than
/// refusing it. The bytes are re-encoded as PNG: the caller has to give the
/// staged reference a `.png` name so the row does not claim the source MIME
/// for bytes that are no longer in it.
///
/// `None` says the bytes are not a picture this crate can decode, or that
/// even a one-pixel PNG would still be too large. Both are refusals, not a
/// silent pass-through of bytes the row would reject later.
pub fn shrink_to_fit(bytes: &[u8], max_bytes: usize) -> Option<FittedImage> {
    if bytes.len() <= max_bytes {
        return None;
    }
    let decoded = image::load_from_memory(bytes).ok()?;
    let mut candidate = decoded.clone();
    loop {
        let mut out = Vec::new();
        candidate
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .ok()?;
        if out.len() <= max_bytes {
            let (width, height) = candidate.dimensions();
            return Some(FittedImage {
                bytes: out,
                width,
                height,
            });
        }
        let (width, height) = candidate.dimensions();
        if width <= 1 && height <= 1 {
            return None;
        }
        let smaller = (
            (width.saturating_mul(3) / 4).max(1),
            (height.saturating_mul(3) / 4).max(1),
        );
        candidate = decoded.thumbnail(smaller.0, smaller.1);
        if candidate.dimensions() == (width, height) {
            return None;
        }
    }
}

/// A conservative estimate of what a picture will cost in prompt tokens.
///
/// PNG carries its pixel size in the header, so its area can be named. For
/// the compressed formats there is no decoder here; four times the byte count
/// is a deliberately high stand-in. An estimate is never a bill: it only
/// decides how soon the history folds.
pub fn estimate_tokens(bytes: &[u8], width: Option<u32>, height: Option<u32>) -> u32 {
    let pixels = match (width, height) {
        (Some(w), Some(h)) => u64::from(w).saturating_mul(u64::from(h)),
        _ => (bytes.len() as u64).saturating_mul(4),
    };
    let tokens = pixels.div_ceil(750);
    tokens.clamp(256, u64::from(u32::MAX)) as u32
}

fn png_size(bytes: &[u8]) -> (Option<u32>, Option<u32>) {
    // PNG: 8 signature bytes, then a 4-byte length and the IHDR tag. The
    // width and height follow as two big-endian u32s.
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return (None, None);
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (Some(width), Some(height))
}

fn fingerprint(bytes: &[u8]) -> u128 {
    let mut first = DefaultHasher::new();
    first.write(bytes);
    let mut second = DefaultHasher::new();
    second.write_u8(0xff);
    second.write(bytes);
    ((u128::from(first.finish())) << 64) | u128::from(second.finish())
}

/// Base64, written here because the crate that serializes a request and the
/// crate that stages a picture must agree on one alphabet.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as u32;
        let b = *chunk.get(1).unwrap_or(&0) as u32;
        let c = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (a << 16) | (b << 8) | c;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
