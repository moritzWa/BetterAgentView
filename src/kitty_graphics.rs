//! Kitty graphics protocol relay for provider-native terminals.
//!
//! A provider such as OpenCode draws inline images by sending APC strings
//! (`ESC _ G ... ESC \`) and decides at startup whether the terminal can show
//! them by asking a query. A provider that starts behind the dashboard has no
//! terminal in front of it to answer, so it fell back to coloured blocks.
//!
//! The relay takes these strings out of the provider's output. It answers
//! queries itself, forwards the commands to the outer terminal only while the
//! provider is in front, and remembers every image and placement so a provider
//! that was behind the dashboard can be shown again with its images in place.

use std::borrow::Cow;

/// Longest APC string kept whole. Direct transfers arrive in chunks of about
/// 4 KiB, so anything larger is not a graphics command worth relaying.
const MAX_APC_BYTES: usize = 1024 * 1024;
/// How much image data is remembered for showing a session again.
const MAX_STORED_BYTES: usize = 48 * 1024 * 1024;
const MAX_STORED_IMAGES: usize = 256;
const MAX_PLACEMENTS: usize = 512;
/// Largest image file read when a provider hands over a path.
const MAX_FILE_BYTES: u64 = 24 * 1024 * 1024;
/// Base64 characters per chunk of a direct transfer, the most the protocol allows.
const CHUNK_CHARS: usize = 4096;

/// Deletes every placement and frees every image in the outer terminal.
pub const DELETE_ALL: &[u8] = b"\x1b_Ga=d,d=A,q=2\x1b\\";

/// Whether the terminal agentview itself runs in shows Kitty graphics. Only
/// then may a provider be told that it can use them.
pub fn outer_terminal_supports_graphics() -> bool {
    use std::sync::OnceLock;
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        let term = std::env::var("TERM").unwrap_or_default();
        let program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        let multiplexed = std::env::var_os("TMUX").is_some_and(|value| !value.is_empty())
            || std::env::var_os("STY").is_some_and(|value| !value.is_empty());
        graphics_terminal(&term, &program, multiplexed)
    })
}

fn graphics_terminal(term: &str, program: &str, multiplexed: bool) -> bool {
    !multiplexed
        && (matches!(term, "xterm-ghostty" | "xterm-kitty")
            || matches!(program, "ghostty" | "WezTerm" | "kitty"))
}

/// One piece of provider output.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Ordinary terminal output, to be shown and tracked as before.
    Text(Cow<'a, [u8]>),
    /// The inside of a graphics command, without the leading `G`.
    Graphics(Vec<u8>),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SplitState {
    #[default]
    Ground,
    /// An ESC arrived and the next byte decides whether it opens an APC.
    Escape,
    /// Inside an APC string.
    Body,
    /// An ESC inside an APC string, possibly its terminator.
    BodyEscape,
}

/// Finds APC strings in a byte stream that arrives in arbitrary pieces.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApcSplitter {
    state: SplitState,
    body: Vec<u8>,
    overflow: bool,
}

impl ApcSplitter {
    pub fn split<'a>(&mut self, bytes: &'a [u8]) -> Vec<Piece<'a>> {
        if self.state == SplitState::Ground && !bytes.contains(&0x1b) {
            return vec![Piece::Text(Cow::Borrowed(bytes))];
        }
        let mut pieces = Vec::new();
        let mut text: Vec<u8> = Vec::new();
        let flush = |text: &mut Vec<u8>, pieces: &mut Vec<Piece<'a>>| {
            if !text.is_empty() {
                pieces.push(Piece::Text(Cow::Owned(std::mem::take(text))));
            }
        };
        for &byte in bytes {
            match self.state {
                SplitState::Ground => {
                    if byte == 0x1b {
                        self.state = SplitState::Escape;
                    } else {
                        text.push(byte);
                    }
                }
                SplitState::Escape => match byte {
                    b'_' => {
                        self.state = SplitState::Body;
                        self.body.clear();
                        self.overflow = false;
                    }
                    0x1b => text.push(0x1b),
                    _ => {
                        text.extend_from_slice(&[0x1b, byte]);
                        self.state = SplitState::Ground;
                    }
                },
                SplitState::Body => match byte {
                    0x1b => self.state = SplitState::BodyEscape,
                    // CAN and SUB cancel the string.
                    0x18 | 0x1a => {
                        self.state = SplitState::Ground;
                        self.body.clear();
                    }
                    _ => self.push_body(byte),
                },
                SplitState::BodyEscape => {
                    if byte == b'\\' {
                        self.state = SplitState::Ground;
                        flush(&mut text, &mut pieces);
                        let body = std::mem::take(&mut self.body);
                        if !self.overflow {
                            match body.split_first() {
                                Some((b'G', rest)) => pieces.push(Piece::Graphics(rest.to_vec())),
                                _ => {
                                    let mut raw = b"\x1b_".to_vec();
                                    raw.extend_from_slice(&body);
                                    raw.extend_from_slice(b"\x1b\\");
                                    pieces.push(Piece::Text(Cow::Owned(raw)));
                                }
                            }
                        }
                    } else {
                        self.push_body(0x1b);
                        self.state = SplitState::Body;
                        self.push_body(byte);
                    }
                }
            }
        }
        flush(&mut text, &mut pieces);
        pieces
    }

    fn push_body(&mut self, byte: u8) {
        if self.overflow {
            return;
        }
        if self.body.len() >= MAX_APC_BYTES {
            self.overflow = true;
            self.body.clear();
        } else {
            self.body.push(byte);
        }
    }
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut accumulator, mut bits) = (0_u32, 0);
    for byte in text.bytes().take_while(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        accumulator = (accumulator << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
            accumulator &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let value = group
            .iter()
            .enumerate()
            .fold(0_u32, |value, (index, byte)| {
                value | u32::from(*byte) << (16 - 8 * index)
            });
        for index in 0..=group.len() {
            out.push(char::from(
                ALPHABET[(value >> (18 - 6 * index) & 63) as usize],
            ));
        }
        for _ in group.len()..3 {
            out.push('=');
        }
    }
    out
}

/// The image a path-based transfer names, as the commands of a direct
/// transfer. A provider may delete its temporary file once the terminal has
/// read it, and a view shown again later could not draw from a file that is
/// gone.
fn direct_transfer(control: &str, parsed: &Control, payload: Option<&str>) -> Option<Vec<Vec<u8>>> {
    let path = String::from_utf8(base64_decode(payload?)?).ok()?;
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let start = parsed.offset.unwrap_or(0).min(bytes.len());
    let end = match parsed.size {
        Some(size) if size > 0 => (start + size).min(bytes.len()),
        _ => bytes.len(),
    };
    let data = base64_encode(&bytes[start..end]);
    let keys: Vec<&str> = control
        .split(',')
        .filter(|pair| {
            !pair.is_empty()
                && !["t=", "S=", "O=", "q=", "m="]
                    .iter()
                    .any(|key| pair.starts_with(key))
        })
        .collect();
    let chunks: Vec<&str> = data
        .as_bytes()
        .chunks(CHUNK_CHARS)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect();
    let last = chunks.len().saturating_sub(1);
    Some(
        chunks
            .iter()
            .enumerate()
            .map(|(index, chunk)| {
                let more = if index < last { "m=1" } else { "m=0" };
                let control = if index == 0 {
                    format!("{},q=2,{more}", keys.join(","))
                } else {
                    format!("q=2,{more}")
                };
                apc(&control, Some(chunk))
            })
            .collect(),
    )
}

#[derive(Debug, Default)]
struct Control {
    medium: Option<u8>,
    size: Option<usize>,
    offset: Option<usize>,
    action: Option<u8>,
    id: Option<u32>,
    number: Option<u32>,
    placement: Option<u32>,
    more: bool,
    quiet: u8,
    delete: Option<u8>,
}

impl Control {
    fn parse(control: &str) -> Self {
        let mut parsed = Self::default();
        for pair in control.split(',') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            match key {
                "a" => parsed.action = value.bytes().next(),
                "t" => parsed.medium = value.bytes().next(),
                "S" => parsed.size = value.parse().ok(),
                "O" => parsed.offset = value.parse().ok(),
                "i" => parsed.id = value.parse().ok(),
                "I" => parsed.number = value.parse().ok(),
                "p" => parsed.placement = value.parse().ok(),
                "m" => parsed.more = value == "1",
                "q" => parsed.quiet = value.parse().unwrap_or(0),
                "d" => parsed.delete = value.bytes().next(),
                _ => {}
            }
        }
        parsed
    }
}

/// The control data with replies switched off and, for placements, the cursor
/// left where it is, so the outer terminal never answers the provider and the
/// screen model and the terminal agree about the cursor.
fn normalized(control: &str, place: bool) -> String {
    let mut out: Vec<&str> = control
        .split(',')
        .filter(|pair| {
            !pair.is_empty() && !pair.starts_with("q=") && !(place && pair.starts_with("C="))
        })
        .collect();
    out.push("q=2");
    if place {
        out.push("C=1");
    }
    out.join(",")
}

fn apc(control: &str, payload: Option<&str>) -> Vec<u8> {
    let mut out = format!("\x1b_G{control}").into_bytes();
    if let Some(payload) = payload {
        out.push(b';');
        out.extend_from_slice(payload.as_bytes());
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

fn reply(
    id: Option<u32>,
    number: Option<u32>,
    placement: Option<u32>,
    quiet: u8,
) -> Option<Vec<u8>> {
    if quiet != 0 {
        return None;
    }
    let mut control = match (id, number) {
        (Some(id), _) => format!("i={id}"),
        (None, Some(number)) => format!("I={number}"),
        (None, None) => return None,
    };
    if let Some(placement) = placement {
        control.push_str(&format!(",p={placement}"));
    }
    Some(apc(&control, Some("OK")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Image {
    id: u32,
    /// Every command of the transfer, already normalized.
    commands: Vec<Vec<u8>>,
    bytes: usize,
    complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Placement {
    image: u32,
    id: u32,
    row: u16,
    column: u16,
    command: Vec<u8>,
}

/// What to do with one graphics command.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Answer for the provider.
    pub reply: Option<Vec<u8>>,
    /// Command for the outer terminal, when the provider is in front.
    pub forward: Option<Vec<u8>>,
}

/// Remembered graphics state of one provider terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsRelay {
    enabled: bool,
    splitter: ApcSplitter,
    images: Vec<Image>,
    placements: Vec<Placement>,
    /// The image a chunked transfer is adding to, with the quiet level and
    /// ids of its first chunk.
    receiving: Option<(u32, Option<u32>, u8)>,
    stored_bytes: usize,
}

impl Default for GraphicsRelay {
    fn default() -> Self {
        Self::new(outer_terminal_supports_graphics())
    }
}

impl GraphicsRelay {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            splitter: ApcSplitter::default(),
            images: Vec::new(),
            placements: Vec::new(),
            receiving: None,
            stored_bytes: 0,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn split<'a>(&mut self, bytes: &'a [u8]) -> Vec<Piece<'a>> {
        self.splitter.split(bytes)
    }

    /// Handles one command. `cursor` is the screen's cursor (row, column) when
    /// the command arrived, which is where a placement is anchored.
    pub fn handle(&mut self, command: &[u8], cursor: (u16, u16)) -> Outcome {
        if !self.enabled {
            return Outcome::default();
        }
        let Ok(command) = std::str::from_utf8(command) else {
            return Outcome::default();
        };
        let (control, payload) = match command.split_once(';') {
            Some((control, payload)) => (control, Some(payload)),
            None => (command, None),
        };
        let parsed = Control::parse(control);
        if let Some((image, ids, quiet)) = self.receiving {
            // Later chunks of a transfer carry only the more flag.
            if parsed.action.is_none() && parsed.id.is_none() {
                return self.chunk(image, ids, quiet, control, payload, parsed.more);
            }
            self.receiving = None;
        }
        match parsed.action.unwrap_or(b't') {
            b'q' => Outcome {
                reply: reply(parsed.id, parsed.number, None, 0),
                forward: None,
            },
            action @ (b't' | b'T') => {
                self.transmit(action == b'T', &parsed, control, payload, cursor)
            }
            b'p' => self.place(&parsed, control, cursor),
            b'd' => self.delete(&parsed, control),
            _ => Outcome {
                reply: None,
                forward: Some(apc(&normalized(control, false), payload)),
            },
        }
    }

    fn transmit(
        &mut self,
        place: bool,
        parsed: &Control,
        control: &str,
        payload: Option<&str>,
        cursor: (u16, u16),
    ) -> Outcome {
        let forwarded = apc(&normalized(control, false), payload);
        let Some(id) = parsed.id else {
            // Without an id the terminal would pick one that cannot be tracked.
            return Outcome {
                reply: None,
                forward: Some(forwarded),
            };
        };
        self.remove_image(id);
        // Remember a file the provider names by its contents, now, while it
        // exists. Shared memory cannot be kept, so such an image is only
        // shown while the provider is in front.
        let (commands, complete) = match parsed.medium {
            Some(b'f' | b't') => match direct_transfer(control, parsed, payload) {
                Some(commands) => (commands, true),
                None => (Vec::new(), false),
            },
            Some(b's') => (Vec::new(), false),
            _ => (vec![forwarded.clone()], !parsed.more),
        };
        // The provider deletes its file as soon as it hears the transfer
        // went through, which is now, so the terminal is given what was read
        // instead of a path it might open too late.
        let forwarded = match parsed.medium {
            Some(b'f' | b't') if complete => commands.concat(),
            _ => forwarded,
        };
        let bytes = commands.iter().map(Vec::len).sum();
        self.stored_bytes += bytes;
        self.images.push(Image {
            id,
            bytes,
            commands,
            complete,
        });
        self.evict();
        if parsed.more {
            self.receiving = Some((id, parsed.number, parsed.quiet));
            return Outcome {
                reply: None,
                forward: Some(forwarded),
            };
        }
        let mut forward = forwarded;
        if place {
            forward.extend(self.record_placement(parsed, control, cursor));
        }
        Outcome {
            reply: reply(Some(id), parsed.number, None, parsed.quiet),
            forward: Some(forward),
        }
    }

    fn chunk(
        &mut self,
        image: u32,
        number: Option<u32>,
        quiet: u8,
        control: &str,
        payload: Option<&str>,
        more: bool,
    ) -> Outcome {
        let forwarded = apc(&normalized(control, false), payload);
        if let Some(stored) = self.images.iter_mut().find(|stored| stored.id == image) {
            stored.bytes += forwarded.len();
            stored.commands.push(forwarded.clone());
            stored.complete = !more;
            self.stored_bytes += forwarded.len();
        }
        self.evict();
        if more {
            return Outcome {
                reply: None,
                forward: Some(forwarded),
            };
        }
        self.receiving = None;
        Outcome {
            reply: reply(Some(image), number, None, quiet),
            forward: Some(forwarded),
        }
    }

    /// Notes a placement made at the cursor and returns the command for the
    /// outer terminal.
    fn record_placement(&mut self, parsed: &Control, control: &str, cursor: (u16, u16)) -> Vec<u8> {
        let command = apc(&normalized(control, true), None);
        if let Some(image) = parsed.id {
            let id = parsed.placement.unwrap_or(0);
            if id != 0 {
                self.placements
                    .retain(|placed| !(placed.image == image && placed.id == id));
            }
            if self.placements.len() >= MAX_PLACEMENTS {
                self.placements.remove(0);
            }
            self.placements.push(Placement {
                image,
                id,
                row: cursor.0,
                column: cursor.1,
                command: command.clone(),
            });
        }
        command
    }

    fn place(&mut self, parsed: &Control, control: &str, cursor: (u16, u16)) -> Outcome {
        let command = self.record_placement(parsed, control, cursor);
        Outcome {
            reply: reply(parsed.id, parsed.number, parsed.placement, parsed.quiet),
            forward: Some(command),
        }
    }

    fn delete(&mut self, parsed: &Control, control: &str) -> Outcome {
        let forward = Some(apc(&normalized(control, false), None));
        match parsed.delete.unwrap_or(b'a') {
            b'a' => self.placements.clear(),
            b'A' => {
                self.placements.clear();
                self.images.clear();
                self.stored_bytes = 0;
            }
            kind @ (b'i' | b'I') => {
                if let Some(id) = parsed.id {
                    match parsed.placement {
                        Some(placement) => self
                            .placements
                            .retain(|placed| !(placed.image == id && placed.id == placement)),
                        None => {
                            self.placements.retain(|placed| placed.image != id);
                            if kind == b'I' {
                                self.remove_image(id);
                            }
                        }
                    }
                }
            }
            // Deletions relative to the cursor or a cell are not tracked: drop
            // the placements rather than bring back one that was removed.
            _ => self.placements.clear(),
        }
        Outcome {
            reply: None,
            forward,
        }
    }

    fn remove_image(&mut self, id: u32) {
        if let Some(position) = self.images.iter().position(|image| image.id == id) {
            self.stored_bytes -= self.images.remove(position).bytes;
        }
        self.placements.retain(|placed| placed.image != id);
        if self
            .receiving
            .is_some_and(|(receiving, _, _)| receiving == id)
        {
            self.receiving = None;
        }
    }

    fn evict(&mut self) {
        while self.images.len() > 1
            && (self.stored_bytes > MAX_STORED_BYTES || self.images.len() > MAX_STORED_IMAGES)
        {
            let oldest = self.images[0].id;
            self.remove_image(oldest);
        }
    }

    /// Whether anything would be drawn by [`GraphicsRelay::replay`].
    pub fn has_placements(&self) -> bool {
        !self.placements.is_empty()
    }

    /// Commands that put the remembered images back on a cleared outer
    /// terminal, for showing the provider again.
    pub fn replay(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        let shown: Vec<u32> = self.placements.iter().map(|placed| placed.image).collect();
        for image in self
            .images
            .iter()
            .filter(|image| image.complete && shown.contains(&image.id))
        {
            for command in &image.commands {
                out.extend_from_slice(command);
            }
        }
        for placed in &self.placements {
            if self
                .images
                .iter()
                .any(|image| image.id == placed.image && image.complete)
            {
                out.extend_from_slice(
                    format!(
                        "\x1b[{};{}H",
                        u32::from(placed.row) + 1,
                        u32::from(placed.column) + 1
                    )
                    .as_bytes(),
                );
                out.extend_from_slice(&placed.command);
            }
        }
        // A transfer still arriving is last: its remaining chunks follow
        // directly, and no other command may come between two chunks.
        if let Some((receiving, _, _)) = self.receiving {
            for image in self.images.iter().filter(|image| image.id == receiving) {
                for command in &image.commands {
                    out.extend_from_slice(command);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graphics(pieces: &[Piece]) -> Vec<String> {
        pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Graphics(body) => Some(String::from_utf8_lossy(body).into_owned()),
                Piece::Text(_) => None,
            })
            .collect()
    }

    fn text(pieces: &[Piece]) -> Vec<u8> {
        pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Text(bytes) => Some(bytes.to_vec()),
                Piece::Graphics(_) => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn plain_output_is_not_copied() {
        let mut splitter = ApcSplitter::default();
        let pieces = splitter.split(b"hello \x08world");
        assert!(matches!(pieces.as_slice(), [Piece::Text(Cow::Borrowed(_))]));
    }

    #[test]
    fn a_graphics_command_is_taken_out_between_text() {
        let mut splitter = ApcSplitter::default();
        let pieces = splitter.split(b"ab\x1b_Ga=q,i=7;AAAA\x1b\\cd\x1b[2J");
        assert_eq!(graphics(&pieces), vec!["a=q,i=7;AAAA"]);
        assert_eq!(text(&pieces), b"abcd\x1b[2J");
    }

    #[test]
    fn a_command_split_across_reads_is_found() {
        let mut splitter = ApcSplitter::default();
        let first = splitter.split(b"x\x1b_Ga=t,i=1;AB");
        assert_eq!(text(&first), b"x");
        assert!(graphics(&first).is_empty());
        let second = splitter.split(b"CD\x1b");
        assert!(graphics(&second).is_empty());
        let third = splitter.split(b"\\y\x1b");
        assert_eq!(graphics(&third), vec!["a=t,i=1;ABCD"]);
        assert_eq!(text(&third), b"y");
        // A lone ESC is held until the next byte shows it is not an APC.
        let fourth = splitter.split(b"[0m");
        assert_eq!(text(&fourth), b"\x1b[0m");
    }

    #[test]
    fn other_apc_strings_and_cancelled_ones() {
        let mut splitter = ApcSplitter::default();
        let pieces = splitter.split(b"\x1b_Xtmux\x1b\\z");
        assert!(graphics(&pieces).is_empty());
        assert_eq!(text(&pieces), b"\x1b_Xtmux\x1b\\z");
        let pieces = splitter.split(b"\x1b_Ga=t\x18ok");
        assert!(graphics(&pieces).is_empty());
        assert_eq!(text(&pieces), b"ok");
    }

    #[test]
    fn an_oversized_command_is_dropped() {
        let mut splitter = ApcSplitter::default();
        let mut bytes = b"\x1b_Ga=t,i=1;".to_vec();
        bytes.extend(std::iter::repeat(b'A').take(MAX_APC_BYTES + 10));
        bytes.extend_from_slice(b"\x1b\\after");
        let pieces = splitter.split(&bytes);
        assert!(graphics(&pieces).is_empty());
        assert_eq!(text(&pieces), b"after");
    }

    #[test]
    fn the_support_probe_is_answered_without_asking_the_terminal() {
        let mut relay = GraphicsRelay::new(true);
        let outcome = relay.handle(b"i=31337,s=1,v=1,a=q,t=d,f=24;AAAA", (0, 0));
        assert_eq!(
            outcome.reply.as_deref(),
            Some(&b"\x1b_Gi=31337;OK\x1b\\"[..])
        );
        assert_eq!(outcome.forward, None);
    }

    #[test]
    fn nothing_is_answered_when_the_terminal_cannot_show_images() {
        let mut relay = GraphicsRelay::new(false);
        let outcome = relay.handle(b"a=q,i=1;AAAA", (0, 0));
        assert_eq!(outcome, Outcome::default());
        assert!(relay.replay().is_empty());
    }

    #[test]
    fn a_transfer_and_placement_are_forwarded_quietly_and_remembered() {
        let mut relay = GraphicsRelay::new(true);
        let sent = relay.handle(b"a=t,f=24,s=1,v=1,i=9,q=0;AAAA", (0, 0));
        assert_eq!(sent.reply.as_deref(), Some(&b"\x1b_Gi=9;OK\x1b\\"[..]));
        assert_eq!(
            sent.forward.as_deref(),
            Some(&b"\x1b_Ga=t,f=24,s=1,v=1,i=9,q=2;AAAA\x1b\\"[..])
        );
        let placed = relay.handle(b"a=p,i=9,p=1,c=16,r=8,C=0,z=-5,q=2", (4, 6));
        assert_eq!(placed.reply, None);
        assert_eq!(
            placed.forward.as_deref(),
            Some(&b"\x1b_Ga=p,i=9,p=1,c=16,r=8,z=-5,q=2,C=1\x1b\\"[..])
        );
        let replay = String::from_utf8(relay.replay()).unwrap();
        assert_eq!(
            replay,
            "\x1b_Ga=t,f=24,s=1,v=1,i=9,q=2;AAAA\x1b\\\x1b[5;7H\x1b_Ga=p,i=9,p=1,c=16,r=8,z=-5,q=2,C=1\x1b\\"
        );
    }

    #[test]
    fn base64_round_trips() {
        for bytes in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0, 255, 128, 7, 9]] {
            assert_eq!(base64_decode(&base64_encode(bytes)).unwrap(), bytes);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_decode("L3RtcC9h").unwrap(), b"/tmp/a");
        assert!(base64_decode("a*b").is_none());
    }

    #[test]
    fn an_image_file_is_kept_by_content_for_after_the_provider_deletes_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shot.png");
        let content: Vec<u8> = (0..10_000_u32).map(|value| (value % 251) as u8).collect();
        std::fs::write(&path, &content).unwrap();
        let mut relay = GraphicsRelay::new(true);
        let command = format!(
            "a=t,t=f,f=100,s=1280,v=800,i=4,q=0;{}",
            base64_encode(path.to_str().unwrap().as_bytes())
        );
        let outcome = relay.handle(command.as_bytes(), (0, 0));
        // The terminal is given the content, not the path, which the provider
        // deletes once it is answered.
        let forwarded = String::from_utf8(outcome.forward.unwrap()).unwrap();
        assert!(!forwarded.contains("t=f"), "{forwarded}");
        assert!(forwarded.starts_with("\x1b_Ga=t,f=100,s=1280,v=800,i=4,q=2,m=1;"));
        assert_eq!(outcome.reply.as_deref(), Some(&b"\x1b_Gi=4;OK\x1b\\"[..]));
        relay.handle(b"a=p,i=4,p=1,c=4,r=2", (2, 3));
        std::fs::remove_file(&path).unwrap();
        let replay = String::from_utf8(relay.replay()).unwrap();
        assert!(!replay.contains("t=f"), "{replay}");
        assert!(
            replay.starts_with("\x1b_Ga=t,f=100,s=1280,v=800,i=4,q=2,m=1;"),
            "{replay}"
        );
        assert!(replay.contains("\x1b_Gq=2,m=0;"), "{replay}");
        let data: String = replay
            .split("\x1b\\")
            .filter_map(|command| command.split_once(';').map(|(_, data)| data.to_owned()))
            .collect();
        assert_eq!(base64_decode(&data).unwrap(), content);
        assert!(replay.ends_with("\x1b[3;4H\x1b_Ga=p,i=4,p=1,c=4,r=2,q=2,C=1\x1b\\"));
    }

    #[test]
    fn an_image_whose_file_cannot_be_read_is_not_replayed() {
        let mut relay = GraphicsRelay::new(true);
        let command = format!("a=t,t=f,f=100,i=5;{}", base64_encode(b"/no/such/file.png"));
        let outcome = relay.handle(command.as_bytes(), (0, 0));
        assert!(outcome.forward.is_some());
        relay.handle(b"a=p,i=5,p=1", (0, 0));
        assert!(relay.replay().is_empty());
    }

    #[test]
    fn a_chunked_transfer_is_replied_to_once_and_replayed_whole() {
        let mut relay = GraphicsRelay::new(true);
        assert_eq!(
            relay.handle(b"a=t,f=100,i=3,m=1,q=0;AAAA", (0, 0)).reply,
            None
        );
        assert_eq!(relay.handle(b"m=1;BBBB", (0, 0)).reply, None);
        let last = relay.handle(b"m=0;CC", (0, 0));
        assert_eq!(last.reply.as_deref(), Some(&b"\x1b_Gi=3;OK\x1b\\"[..]));
        assert_eq!(
            last.forward.as_deref(),
            Some(&b"\x1b_Gm=0,q=2;CC\x1b\\"[..])
        );
        relay.handle(b"a=p,i=3,q=2", (1, 1));
        let replay = String::from_utf8(relay.replay()).unwrap();
        assert!(replay.starts_with(
            "\x1b_Ga=t,f=100,i=3,m=1,q=2;AAAA\x1b\\\x1b_Gm=1,q=2;BBBB\x1b\\\x1b_Gm=0,q=2;CC\x1b\\"
        ));
        assert!(replay.ends_with("\x1b[2;2H\x1b_Ga=p,i=3,q=2,C=1\x1b\\"));
    }

    #[test]
    fn a_transfer_still_arriving_is_replayed_last_so_its_next_chunks_fit() {
        let mut relay = GraphicsRelay::new(true);
        relay.handle(b"a=t,f=100,i=1;AAAA", (0, 0));
        relay.handle(b"a=p,i=1,p=1", (1, 1));
        relay.handle(b"a=t,f=100,i=2,m=1;BBBB", (0, 0));
        relay.handle(b"m=1;CCCC", (0, 0));
        let replay = String::from_utf8(relay.replay()).unwrap();
        assert_eq!(
            replay,
            "\x1b_Ga=t,f=100,i=1,q=2;AAAA\x1b\\\x1b[2;2H\x1b_Ga=p,i=1,p=1,q=2,C=1\x1b\\\x1b_Ga=t,f=100,i=2,m=1,q=2;BBBB\x1b\\\x1b_Gm=1,q=2;CCCC\x1b\\"
        );
        let last = relay.handle(b"m=0;DD", (0, 0));
        assert_eq!(
            last.forward.as_deref(),
            Some(&b"\x1b_Gm=0,q=2;DD\x1b\\"[..])
        );
        relay.handle(b"a=p,i=2,p=1", (3, 3));
        assert!(String::from_utf8(relay.replay())
            .unwrap()
            .ends_with("\x1b[4;4H\x1b_Ga=p,i=2,p=1,q=2,C=1\x1b\\"));
    }

    #[test]
    fn transmit_and_display_places_at_the_cursor() {
        let mut relay = GraphicsRelay::new(true);
        let outcome = relay.handle(b"a=T,i=2,f=24,s=1,v=1,c=3,r=2;AAAA", (10, 20));
        assert_eq!(outcome.reply.as_deref(), Some(&b"\x1b_Gi=2;OK\x1b\\"[..]));
        let forwarded = String::from_utf8(outcome.forward.unwrap()).unwrap();
        assert!(
            forwarded.ends_with("\x1b_Ga=T,i=2,f=24,s=1,v=1,c=3,r=2,q=2,C=1\x1b\\"),
            "{forwarded}"
        );
        assert!(String::from_utf8(relay.replay())
            .unwrap()
            .contains("\x1b[11;21H"));
    }

    #[test]
    fn deleting_forgets_placements_and_images() {
        let mut relay = GraphicsRelay::new(true);
        relay.handle(b"a=t,i=1,f=24,s=1,v=1;AAAA", (0, 0));
        relay.handle(b"a=t,i=2,f=24,s=1,v=1;AAAA", (0, 0));
        relay.handle(b"a=p,i=1,p=1", (0, 0));
        relay.handle(b"a=p,i=1,p=2", (1, 0));
        relay.handle(b"a=p,i=2,p=1", (2, 0));
        let removed = relay.handle(b"a=d,d=i,i=1,p=1", (0, 0));
        assert_eq!(
            removed.forward.as_deref(),
            Some(&b"\x1b_Ga=d,d=i,i=1,p=1,q=2\x1b\\"[..])
        );
        assert_eq!(relay.replay().iter().filter(|b| **b == b'H').count(), 2);
        relay.handle(b"a=d,d=I,i=1", (0, 0));
        assert_eq!(relay.replay().iter().filter(|b| **b == b'H').count(), 1);
        relay.handle(b"a=d,d=x,x=1", (0, 0));
        assert!(!relay.has_placements());
        relay.handle(b"a=p,i=2,p=1", (2, 0));
        relay.handle(b"a=d,d=A", (0, 0));
        assert!(!relay.has_placements());
        assert!(relay.replay().is_empty());
    }

    #[test]
    fn placing_again_moves_a_placement() {
        let mut relay = GraphicsRelay::new(true);
        relay.handle(b"a=t,i=1,f=24,s=1,v=1;AAAA", (0, 0));
        relay.handle(b"a=p,i=1,p=1", (3, 3));
        relay.handle(b"a=p,i=1,p=1", (5, 5));
        let replay = String::from_utf8(relay.replay()).unwrap();
        assert!(replay.contains("\x1b[6;6H"));
        assert!(!replay.contains("\x1b[4;4H"));
    }

    #[test]
    fn a_placement_of_an_unknown_image_is_not_replayed() {
        let mut relay = GraphicsRelay::new(true);
        relay.handle(b"a=p,i=77,p=1", (0, 0));
        assert!(relay.replay().is_empty());
    }

    #[test]
    fn stored_images_are_bounded() {
        let mut relay = GraphicsRelay::new(true);
        let payload = "A".repeat(900 * 1024);
        for id in 1..=80_u32 {
            relay.handle(
                format!("a=t,i={id},f=24,s=1,v=1;{payload}").as_bytes(),
                (0, 0),
            );
        }
        assert!(relay.stored_bytes <= MAX_STORED_BYTES);
        assert!(relay.images.iter().all(|image| image.id > 20));
    }

    #[test]
    fn only_graphics_terminals_outside_a_multiplexer_qualify() {
        assert!(graphics_terminal("xterm-ghostty", "", false));
        assert!(graphics_terminal("xterm-256color", "WezTerm", false));
        assert!(!graphics_terminal("xterm-ghostty", "ghostty", true));
        assert!(!graphics_terminal(
            "xterm-256color",
            "Apple_Terminal",
            false
        ));
    }
}
