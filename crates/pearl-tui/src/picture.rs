//! picture --- reading a screenshot off the system clipboard on a human key.
//!
//! The terminal owns the selection and bracketed paste carries text, so a
//! copied picture cannot arrive as key input. The surface asks the operating
//! system, once, when the human presses the picture key. Three platforms,
//! three commands; the failure of any of them is a visible notice rather than
//! a silent gap in the draft (ADR 108).
//!
//! Nothing here writes. The opposite direction -- handing text back through
//! OSC 52 -- is `clipboard`, and the two are kept apart because neither is the
//! inverse of the other.

use std::sync::Arc;

use pearl_image::ImageMime;

/// Ten megabytes of clipboard bytes, the same human guard a pasted path gets.
pub const MAX_CLIPBOARD_BYTES: usize = pearl_image::MAX_BYTES_PER_ROW;

/// The bytes the system clipboard offered, and the type they are. There is no
/// path: the clipboard has no stable file, so the surface copies these bytes
/// into its own scratch before the row keeps them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardPicture {
    pub bytes: Vec<u8>,
    pub mime: ImageMime,
}

impl ClipboardPicture {
    pub fn png(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            bytes: bytes.into(),
            mime: ImageMime::Png,
        }
    }

    /// The stable name the row shows. The synthetic extension is what lets
    /// `ImageRef::new` name the MIME without inventing a second path parser.
    pub fn name(&self) -> &'static str {
        match self.mime {
            ImageMime::Png => "clipboard.png",
            ImageMime::Jpeg => "clipboard.jpg",
            ImageMime::WebP => "clipboard.webp",
            ImageMime::Gif => "clipboard.gif",
            _ => "clipboard.png",
        }
    }
}

/// A reader the surface can call on the human's key. Injected so a story never
/// touches a real clipboard, and the core, log, provider and runner never
/// learn that a clipboard exists. `None` means there was no picture to read;
/// the reader itself reports a platform failure the same way.
pub type PictureProbe = Arc<dyn Fn() -> Option<ClipboardPicture> + Send + Sync + 'static>;

/// The default reader: ask the platform for a PNG on the clipboard. Every
/// command writes bytes to stdout; a missing tool or a clipboard holding text
/// gives nothing, which the surface reports as "no picture on the clipboard".
pub fn read_clipboard() -> Option<ClipboardPicture> {
    #[cfg(target_os = "macos")]
    let run = || {
        // AppleScript prints `«data PNGf<hex>»`, not raw bytes. The wrapper
        // is stripped and the hex decoded here so the probe hands back the
        // same PNG bytes the row would have got from a file.
        command("osascript", &["-e", "the clipboard as «class PNGf»"])
            .and_then(|raw| decode_applescript_png(&raw))
    };
    #[cfg(target_os = "windows")]
    let run = || {
        command(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "Add-Type -AssemblyName System.Windows.Forms; \
                 $img = [System.Windows.Forms.Clipboard]::GetImage(); \
                 if ($img -ne $null) { \
                   $ms = New-Object System.IO.MemoryStream; \
                   $img.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); \
                   [Console]::OpenStandardOutput().Write($ms.ToArray(), 0, $ms.Length) \
                 }",
            ],
        )
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let run = || {
        // X11 first, then a Wayland portal. A machine with neither gives
        // nothing, which the surface says instead of pretending a picture
        // arrived.
        command(
            "xclip",
            &["-selection", "clipboard", "-t", "image/png", "-o"],
        )
        .or_else(|| command("wl-paste", &["--type", "image/png"]))
    };

    run().map(ClipboardPicture::png)
}

/// Run a reader command and take its stdout as bytes. stderr is dropped: a
/// tool that cannot read the clipboard is the same answer to the human as an
/// empty one, and neither should paint the draft with a shell error.
fn command(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    Some(output.stdout)
}

/// AppleScript writes a picture as `«data PNGf<hex bytes>»`. Decode that one
/// wrapper; a clipboard holding text yields no PNGf and gives nothing.
#[cfg(target_os = "macos")]
fn decode_applescript_png(raw: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(raw).ok()?.trim();
    let hex = text.strip_prefix("«data PNGf")?.strip_suffix('»')?;
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    let hex = hex.as_bytes();
    for pair in hex.chunks(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        bytes.push((hi * 16 + lo) as u8);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn given_applescript_png_wrapper_when_decoded_then_the_png_bytes_come_back() {
        let png = b"\x89PNG\r\n\x1a\nbody";
        let hex: String = png.iter().map(|b| format!("{b:02x}")).collect();
        let wrapped = format!("«data PNGf{hex}»\n");
        assert_eq!(
            super::decode_applescript_png(wrapped.as_bytes()).unwrap(),
            png.to_vec()
        );
        assert!(super::decode_applescript_png("«data PNGf0»".as_bytes()).is_none());
    }

    #[test]
    fn given_each_type_when_the_name_is_asked_then_the_extension_matches_the_mime() {
        assert_eq!(ClipboardPicture::png(b"x").name(), "clipboard.png");
        assert_eq!(
            ClipboardPicture {
                bytes: vec![],
                mime: ImageMime::Jpeg
            }
            .name(),
            "clipboard.jpg"
        );
    }
}
