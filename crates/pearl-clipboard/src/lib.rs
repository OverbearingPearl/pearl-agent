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

/// A picture flavour in the order the platform commands try it. PNG first
/// because screenshots land there; the rest are the formats `pearl-image`
/// already accepts from a path, so clipboard pixels behave like pasted ones.
#[allow(dead_code)] // each platform reads a different field of the same table
struct PictureTarget {
    mime: ImageMime,
    target: &'static str,
    apple_tag: &'static str,
}

#[allow(dead_code)] // each platform reads a different field of the same table
const PICTURE_TARGETS: &[PictureTarget] = &[
    PictureTarget {
        mime: ImageMime::Png,
        target: "image/png",
        apple_tag: "PNGf",
    },
    PictureTarget {
        mime: ImageMime::Jpeg,
        target: "image/jpeg",
        apple_tag: "JPEG",
    },
    PictureTarget {
        mime: ImageMime::WebP,
        target: "image/webp",
        apple_tag: "WEBP",
    },
    PictureTarget {
        mime: ImageMime::Gif,
        target: "image/gif",
        apple_tag: "GIFf",
    },
];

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
        let ask = || {
            // AppleScript prints `«data PNGf<hex>»` (or the matching tag for
            // another flavour), not raw bytes. Try each tag in order; a
            // clipboard holding text yields none of them.
            PICTURE_TARGETS.iter().find_map(|kind| {
                let script = format!("the clipboard as «class {}»", kind.apple_tag);
                read("osascript", &["-e", script.as_str()], None)
                    .and_then(|raw| decode_applescript_data(&raw, kind.apple_tag))
                    .map(|bytes| ClipboardPicture {
                        bytes,
                        mime: kind.mime,
                    })
            })
        };
        #[cfg(target_os = "windows")]
        let ask = || {
            // GetImage hands back pixels, not a flavour; saving as PNG gives
            // the same bytes PEARL gets from a pasted screenshot path.
            read(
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
            .map(ClipboardPicture::png)
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let ask = || {
            // X11 first, then a Wayland portal. A machine with neither gives
            // nothing, which the surface says instead of pretending a
            // picture arrived.
            PICTURE_TARGETS.iter().find_map(|kind| {
                read(
                    "xclip",
                    &["-selection", "clipboard", "-t", kind.target, "-o"],
                    None,
                )
                .or_else(|| read("wl-paste", &["--type", kind.target], None))
                .map(|bytes| ClipboardPicture {
                    bytes,
                    mime: kind.mime,
                })
            })
        };

        ask()
    }

    fn read_text(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        let ask = || read("pbpaste", &[], None);
        #[cfg(target_os = "windows")]
        let ask = || {
            read(
                "powershell",
                &["-NoProfile", "-Command", "Get-Clipboard -Raw"],
                None,
            )
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let ask = || {
            read("xclip", &["-selection", "clipboard", "-o"], None)
                .or_else(|| read("wl-paste", &[], None))
        };

        ask().and_then(words)
    }

    fn write_text(&self, words: &str) -> bool {
        #[cfg(target_os = "macos")]
        let ask = || run("pbcopy", &[], Some(words.as_bytes()));
        #[cfg(target_os = "windows")]
        let ask = || {
            // Set-Clipboard does not read stdin on its own: the words must be
            // piped into it or Windows copies an empty selection.
            run(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    "[Console]::In.ReadToEnd() | Set-Clipboard",
                ],
                Some(words.as_bytes()),
            )
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let ask = || {
            run(
                "xclip",
                &["-selection", "clipboard"],
                Some(words.as_bytes()),
            )
            .or_else(|| run("wl-copy", &[], Some(words.as_bytes())))
        };

        ask().is_some()
    }
}

/// A handle the surface holds. Injected so a story installs a fake and never
/// forks a platform command.
pub type AnyClipboard = Arc<dyn Clipboard>;

/// Run a platform command. Exit status is the answer; stdout is returned only
/// because readers need it. A successful write has no stdout at all, so
/// callers that need bytes ask [`read`] instead of treating silence as
/// failure. stderr is dropped: a tool that cannot reach the clipboard is the
/// same answer to the human as an empty one, and neither should paint the
/// draft with a shell error.
fn run(program: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<Vec<u8>> {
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
        // A tool that exits before reading everything closes the pipe; that
        // is not a failed clipboard write. `true` does it on CI, and a sink
        // that took what it needed can do it anywhere. The child's exit
        // status below is the authority on whether the command worked.
        let _ = pipe.write_all(bytes);
    }
    let output = child.wait_with_output().ok()?;
    output.status.success().then_some(output.stdout)
}

/// A reader must actually produce bytes. An empty clipboard and a missing
/// tool look the same to the surface, and neither is worth a notice.
fn read(program: &str, args: &[&str], stdin: Option<&[u8]>) -> Option<Vec<u8>> {
    let bytes = run(program, args, stdin)?;
    (!bytes.is_empty()).then_some(bytes)
}

/// The clipboard's text, exactly as the platform gave it. A trailing break
/// carries vim's linewise meaning, and a run of spaces is still something the
/// human copied: neither may be trimmed away here.
fn words(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    (!text.is_empty()).then_some(text)
}

/// AppleScript writes a picture as `«data <tag><hex bytes>»`. Decode whichever
/// tag matched; a clipboard holding text yields none of them and gives nothing.
#[cfg(target_os = "macos")]
fn decode_applescript_data(raw: &[u8], tag: &str) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(raw).ok()?.trim();
    let prefix = format!("«data {tag}");
    let hex = text.strip_prefix(&prefix)?.strip_suffix('»')?;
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
    fn given_applescript_wrappers_when_decoded_then_the_picture_bytes_come_back() {
        for (tag, bytes) in [
            ("PNGf", b"\x89PNG\r\n\x1a\nbody".to_vec()),
            ("JPEG", b"\xff\xd8\xff\xe0body".to_vec()),
        ] {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let wrapped = format!("«data {tag}{hex}»\n");
            assert_eq!(
                super::decode_applescript_data(wrapped.as_bytes(), tag).unwrap(),
                bytes
            );
        }
        assert!(super::decode_applescript_data("«data PNGf0»".as_bytes(), "PNGf").is_none());
    }

    #[test]
    fn given_every_picture_target_when_named_then_the_name_matches_the_mime() {
        for target in super::PICTURE_TARGETS {
            let picture = super::ClipboardPicture {
                bytes: Vec::new(),
                mime: target.mime,
            };
            assert_eq!(
                picture.name().split('.').next_back().unwrap(),
                match target.mime {
                    ImageMime::Png => "png",
                    ImageMime::Jpeg => "jpg",
                    ImageMime::WebP => "webp",
                    ImageMime::Gif => "gif",
                    _ => panic!("unknown mime"),
                }
            );
        }
    }

    #[test]
    fn given_a_silent_successful_write_when_the_command_runs_then_it_succeeds() {
        // pbcopy, xclip, wl-copy and Set-Clipboard all succeed with no stdout.
        // Treating that as failure would make every mirrored yank a no-op.
        #[cfg(unix)]
        let outcome = super::run("true", &[], Some(b"words"));
        #[cfg(windows)]
        let outcome = super::run("cmd", &["/C", "exit", "0"], Some(b"words"));
        assert_eq!(outcome, Some(Vec::new()));
    }

    #[test]
    fn given_words_with_a_trailing_break_when_read_then_the_break_survives() {
        assert_eq!(
            super::words(b"one\ntwo\n".to_vec()).as_deref(),
            Some("one\ntwo\n")
        );
        assert_eq!(super::words(b"   ".to_vec()).as_deref(), Some("   "));
        assert_eq!(super::words(Vec::new()), None);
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
