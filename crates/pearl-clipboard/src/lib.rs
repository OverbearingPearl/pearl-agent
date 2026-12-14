//! clipboard --- the system clipboard in both directions, on three platforms.
//!
//! A terminal hands a program text through bracketed paste and never pixels;
//! an OSC 52 write has no readback. The clipboard a human actually uses lives
//! outside the terminal, and reaching it means asking the operating system.
//! This crate owns that one question in both directions: read words or a
//! picture off the clipboard, and put words back (ADR 108, ADR 110).
//!
//! A surface injects the implementation, so a story hands fixed bytes and no
//! test touches a real clipboard. The image types and the human's size guard
//! come from `pearl-image`; nothing here knows a row, a provider or a queue.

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

/// The three things the surface can ask of a clipboard. Kept as one trait so
/// a story can answer all three with fixed values, and so the surface never
/// learns which platform command answers them.
pub trait Clipboard: Send + Sync + 'static {
    /// The picture on the clipboard, if there is one. A clipboard holding
    /// only words, or a missing platform tool, gives `None`.
    fn read_picture(&self) -> Option<ClipboardPicture>;

    /// The words on the clipboard, if there are any. A picture-only clipboard
    /// gives `None`, so words and pixels never compete for the same paste.
    fn read_text(&self) -> Option<String>;

    /// Put words onto the clipboard. Used to mirror an internal yank out so
    /// the editor register and the system clipboard are one pool. Returns
    /// whether the platform accepted the write.
    fn write_text(&self, words: &str) -> bool;
}

/// The real clipboard: ask the platform. Each direction is a separate command
/// because reading pixels and reading words are different flavours on every
/// OS, and writing has no readback at all.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn read_picture(&self) -> Option<ClipboardPicture> {
        #[cfg(target_os = "macos")]
        let run = || {
            // AppleScript prints `«data PNGf<hex>»`, not raw bytes. The
            // wrapper is stripped and the hex decoded here so the probe
            // hands back the same PNG bytes a file would have given.
            command("osascript", &["-e", "the clipboard as «class PNGf»"], None)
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
                None,
            )
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let run = || {
            // X11 first, then a Wayland portal. A machine with neither gives
            // nothing, which the surface says instead of pretending a
            // picture arrived.
            command(
                "xclip",
                &["-selection", "clipboard", "-t", "image/png", "-o"],
                None,
            )
            .or_else(|| command("wl-paste", &["--type", "image/png"], None))
        };

        run().map(ClipboardPicture::png)
    }

    fn read_text(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        let run = || command("pbpaste", &[], None);
        #[cfg(target_os = "windows")]
        let run = || {
            command(
                "powershell",
                &["-NoProfile", "-Command", "Get-Clipboard -Raw"],
                None,
            )
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let run = || {
            command("xclip", &["-selection", "clipboard", "-o"], None)
                .or_else(|| command("wl-paste", &[], None))
        };

        run()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| {
                let trimmed = text.trim_end_matches(['\n', '\r']).to_string();
                (!trimmed.is_empty()).then_some(trimmed)
            })
    }

    fn write_text(&self, words: &str) -> bool {
        #[cfg(target_os = "macos")]
        let run = || command("pbcopy", &[], Some(words.as_bytes()));
        #[cfg(target_os = "windows")]
        let run = || {
            command(
                "powershell",
                &["-NoProfile", "-Command", "Set-Clipboard"],
                Some(words.as_bytes()),
            )
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let run = || {
            command(
                "xclip",
                &["-selection", "clipboard"],
                Some(words.as_bytes()),
            )
            .or_else(|| command("wl-copy", &[], Some(words.as_bytes())))
        };

        run().is_some()
    }
}

/// A handle the surface holds. Injected so a story installs a fake and never
/// forks a platform command.
pub type AnyClipboard = Arc<dyn Clipboard>;

/// Run a reader command and take its stdout as bytes. Optional stdin lets a
/// write hand words to the platform tool. stderr is dropped: a tool that
/// cannot reach the clipboard is the same answer to the human as an empty
/// one, and neither should paint the draft with a shell error.
fn command(program: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<Vec<u8>> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(bytes).ok()?;
    }
    let output = child.wait_with_output().ok()?;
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
