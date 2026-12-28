//! The dashboard's keys, decoded from the terminal's bytes by assh itself.
//!
//! crossterm's reader keeps bytes it has read and not yet turned into an
//! event, such as the start of a paste, where nothing else can see them:
//! a tab that opened then received the rest of the paste as typed keys,
//! and the lock could not drop a paste that spanned it. Decoding here
//! keeps every byte in view, so what has begun can be handed to the tab
//! that opens, or dropped up to its end.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use std::time::{Duration, Instant};
use zeroize::Zeroize;

/// A lone Escape is the key once this long passes without the rest of a
/// sequence, as a terminal sends a sequence in one go.
pub const ESCAPE_WAIT: Duration = Duration::from_millis(30);
/// A paste that receives nothing for this long has stopped for good: it
/// is dropped, and what comes next is keys again. A terminal sends a
/// paste in one go.
pub const PASTE_STALL: Duration = Duration::from_secs(2);
/// A paste kept for the dashboard is cut off past this size: the rest is
/// dropped, never turned into keys.
pub const PASTE_LIMIT: usize = if cfg!(test) { 1024 } else { 64 * 1024 * 1024 };
/// An unfinished sequence longer than this is not one: it is dropped.
const SEQUENCE_LIMIT: usize = 4096;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Default)]
pub struct Decoder {
    /// Bytes of a key or a sequence that has not ended yet.
    pending: Vec<u8>,
    pending_since: Option<Instant>,
    /// A paste under way: its text so far, without the opening marker.
    paste: Option<Vec<u8>>,
    /// When the paste under way last received a byte.
    paste_since: Option<Instant>,
    /// Whether what is dropped began at the lock: it is dropped to its end
    /// however late, while anything else dropped gives up when it stops.
    lock_drop: bool,
    /// Bytes of a paste being dropped so far, and since when.
    dropped: u64,
    dropped_since: Option<Instant>,
    /// Whether the paste under way is dropped when it ends.
    dropping: bool,
    /// Whether the paste under way began while the dashboard waited for
    /// more of a key sequence: it is the dashboard's, never a tab's.
    kept: bool,
    /// Whether a paste that `pending` opens is dropped: it had begun when
    /// input was discarded.
    drop_opener: bool,
    /// Whether a paste that `pending` opens is the dashboard's: it began
    /// while the dashboard waited for more of a key sequence.
    keep_opener: bool,
    /// Decoded keys and pastes, oldest from `head` on. A slot taken is
    /// overwritten at once, as a key may be part of a password.
    events: Vec<Event>,
    head: usize,
    /// Whether the paste under way, or the opener in `pending`, began
    /// while the lock was shown: if it stops, it is dropped to its end
    /// instead of given up.
    at_lock: bool,
    /// Whether `pending` began with an eight-bit control.
    pending_c1: bool,
    /// Whether `pending` outgrew `SEQUENCE_LIMIT`: only its start and its
    /// last byte are kept, to find its end, and it makes no key.
    overflow: bool,
    /// Whether a paste outgrew `PASTE_LIMIT` since this was last asked.
    too_large: bool,
    /// How many bytes the paste under way has received.
    paste_bytes: usize,
    /// Whether every paste is dropped and no event kept, for a decoder
    /// that only follows where input ends (see `follow`).
    drop_all: bool,
}

/// What a tab handed `bytes` shares until it has read them (see
/// `crate::terminal::direct::Tabs::paste_state`): the paste or opener they
/// end in, so that a tab which stops before reading them does not lose it.
pub fn handoff_state(bytes: &[u8]) -> u8 {
    let mut decoder = Decoder::follower();
    decoder.feed(bytes, Instant::now());
    decoder.unfinished_state()
}

/// How many bytes of the paste's closing marker `paste` ends with.
pub fn end_marker_matched(paste: &[u8]) -> usize {
    (1..PASTE_END.len())
        .rev()
        .find(|&len| paste.ends_with(&PASTE_END[..len]))
        .unwrap_or(0)
}

/// What the start of `pending` is.
enum Parsed {
    /// Not complete yet.
    Incomplete,
    /// `len` bytes that make `event`, or nothing the dashboard uses, such
    /// as a reply the terminal sent by itself.
    Done { event: Option<Event>, len: usize },
    /// `len` bytes that open a paste.
    PasteStart { len: usize },
}

impl Decoder {
    /// Decodes `bytes`, which came after everything fed before.
    pub fn feed(&mut self, bytes: &[u8], now: Instant) {
        if self.paste.is_some() && !bytes.is_empty() {
            self.paste_since = Some(now);
        }
        if self.paste.is_some() && self.dropping {
            self.dropped += bytes.len() as u64;
        }
        for &byte in bytes {
            if let Some(paste) = &mut self.paste {
                // Past the limit it is dropped, and told, once. More bytes
                // than the limit and a partial end marker can hold are over
                // it, whatever is kept of them.
                if self.paste_bytes == PASTE_LIMIT + PASTE_END.len() {
                    self.too_large |= !self.dropping || self.drop_all;
                    self.dropping = true;
                    self.dropped_since.get_or_insert(now);
                }
                self.paste_bytes = self.paste_bytes.saturating_add(1);
                // Dropped, only the end marker is looked for: what came
                // before it is wiped.
                if self.dropping {
                    let excess = paste.len().saturating_sub(PASTE_END.len() - 1);
                    paste[..excess].zeroize();
                    paste.drain(..excess);
                }
                paste.push(byte);
                if paste.ends_with(PASTE_END) {
                    let mut text = self.paste.take().unwrap_or_default();
                    let end = text.len() - PASTE_END.len();
                    self.kept = false;
                    self.lock_drop = false;
                    self.at_lock = false;
                    self.dropped = 0;
                    self.dropped_since = None;
                    if !self.dropping {
                        self.emit(Event::Paste(
                            String::from_utf8_lossy(&text[..end]).into_owned(),
                        ));
                    }
                    self.dropping = false;
                    // A paste may hold a password.
                    text.zeroize();
                }
                continue;
            }
            if self.pending.is_empty() {
                self.overflow = false;
                self.pending_c1 = false;
            }
            // A lone Escape dropped, such as one typed at the lock, that no
            // opener follows is dropped alone: what follows is read by
            // itself, never as that key with Alt.
            if self.drop_opener && self.pending == [0x1b] && byte != b'[' {
                self.pending.clear();
                self.drop_opener = false;
                self.lock_drop = false;
                self.at_lock = false;
            }
            match (self.pending.as_slice(), byte) {
                // An eight-bit control, as a raw byte or encoded in UTF-8,
                // is read as its seven-bit form: `CSI` as `ESC [`.
                ([] | [0xc2], 0x80..=0x9f) => {
                    self.pending.clear();
                    self.pending.extend([0x1b, byte - 0x40]);
                    self.pending_c1 = true;
                }
                _ => self.pending.push(byte),
            }
            // A sequence that advances, such as a long reply arriving in
            // parts, waits anew for its rest.
            self.pending_since = Some(now);
            self.decode(now);
        }
    }

    fn decode(&mut self, now: Instant) {
        while !self.pending.is_empty() && self.paste.is_none() {
            match parse(&self.pending) {
                Parsed::Incomplete if self.pending.len() <= SEQUENCE_LIMIT && !self.overflow => {
                    return;
                }
                // Too long to be a key, but its rest is still no key: it is
                // read to its end, keeping its start and its last byte, so
                // that each further byte is looked at once.
                Parsed::Incomplete => {
                    let last = self.pending.len() - 1;
                    self.pending[2..last].zeroize();
                    self.pending.drain(2..last);
                    self.overflow = true;
                    return;
                }
                Parsed::Done { event, len } => {
                    self.pending.drain(..len);
                    self.pending_c1 = false;
                    if !std::mem::take(&mut self.overflow)
                        && let Some(event) = event
                    {
                        self.emit(event);
                    }
                    self.at_lock = false;
                    self.drop_opener = false;
                    self.keep_opener = false;
                    self.lock_drop = false;
                    // What is left, such as a fresh Escape, waits from now.
                    self.pending_since = Some(now);
                }
                // Assh never asks for eight-bit controls, and a tab reads only
                // the seven-bit markers: an eight-bit one opens nothing.
                Parsed::PasteStart { len } if std::mem::take(&mut self.pending_c1) => {
                    self.pending.drain(..len);
                    self.pending_since = Some(now);
                }
                Parsed::PasteStart { len } => {
                    self.pending.drain(..len);
                    // What followed the marker is the paste's text.
                    let rest = std::mem::take(&mut self.pending);
                    self.pending_since = None;
                    self.paste = Some(vec![]);
                    self.paste_bytes = 0;
                    self.paste_since = Some(now);
                    self.dropping = std::mem::take(&mut self.drop_opener) || self.drop_all;
                    if self.dropping {
                        self.dropped_since = Some(now);
                    }
                    self.kept = std::mem::take(&mut self.keep_opener) && !self.dropping;
                    self.feed(&rest, now);
                    return;
                }
            }
        }
        if self.pending.is_empty() {
            self.pending_since = None;
        }
    }

    /// The next key or paste, oldest first.
    pub fn next(&mut self) -> Option<Event> {
        let slot = self.events.get_mut(self.head)?;
        let event = std::mem::replace(slot, WIPED);
        // Kept from being optimised away as a write never read.
        std::hint::black_box(&self.events[self.head]);
        self.head += 1;
        if self.head == self.events.len() {
            self.events.clear();
            self.head = 0;
        }
        Some(event)
    }

    pub fn has_events(&self) -> bool {
        self.head < self.events.len()
    }

    /// When something waits no longer: a lone Escape or the start of a
    /// sequence for its rest, or a paste that stopped for its end.
    pub fn escape_deadline(&self) -> Option<Instant> {
        if self.paste.is_some() {
            // A paste begun at the lock is dropped to its end however late
            // that comes, as its rest must never become keys.
            if self.dropping && self.lock_drop {
                return None;
            }
            return self.paste_since.map(|since| since + PASTE_STALL);
        }
        // So is the one an opener dropped at the lock starts. A lone Escape
        // is not one yet: it gives up as any other paste would.
        let opener = self.pending.len() >= 2 && self.opener_pending();
        if self.drop_opener && self.lock_drop && opener {
            return None;
        }
        // One dropped for another reason, such as a tab switch, gives up
        // as a paste would.
        let wait = if self.drop_opener && self.opener_pending() {
            PASTE_STALL
        } else if self.pending.len() >= 2 && PASTE_START.starts_with(&self.pending) {
            // As long as a paste waits: one whose marker is lost would reach
            // a tab as typed keys. Alt+[ means nothing to the dashboard.
            PASTE_STALL
        } else {
            ESCAPE_WAIT
        };
        self.pending_since.map(|since| since + wait)
    }

    /// Settles what waited past its deadline: a lone Escape is the key,
    /// Escape and one byte is that key with Alt, a stopped paste and
    /// anything else are dropped.
    pub fn expire(&mut self, now: Instant) {
        if self.escape_deadline().is_none_or(|deadline| now < deadline) {
            return;
        }
        // Begun at the lock, it is dropped to its end, never given up.
        if self.at_lock && (self.paste.is_some() || self.long_opener_pending()) {
            self.at_lock = false;
            // Also one already dropped for its size.
            self.lock_drop = true;
            self.drop_paste_at_lock();
            return;
        }
        if let Some(mut paste) = self.paste.take() {
            paste.zeroize();
            self.paste_since = None;
            self.dropping = false;
            self.kept = false;
            self.lock_drop = false;
            self.dropped = 0;
            self.dropped_since = None;
            return;
        }
        self.keep_opener = false;
        self.lock_drop = false;
        self.at_lock = false;
        let pending = std::mem::take(&mut self.pending);
        self.pending_since = None;
        if std::mem::take(&mut self.drop_opener) {
            return;
        }
        match pending.as_slice() {
            [0x1b] => self.emit(key(KeyCode::Esc, KeyModifiers::NONE)),
            [0x1b, byte] => {
                if let Parsed::Done {
                    event: Some(Event::Key(mut key)),
                    ..
                } = parse_plain(&[*byte])
                {
                    key.modifiers |= KeyModifiers::ALT;
                    self.emit(Event::Key(key));
                }
            }
            _ => {}
        }
    }

    /// Takes what has begun and not ended, as the bytes the terminal sent:
    /// the tab that opens now reads them first, and the rest after them.
    /// A paste the dashboard keeps or drops is not handed over, and no tab
    /// opens until it ends (see `holds_paste`).
    pub fn take_unfinished(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        if !self.holds_paste()
            && let Some(paste) = self.paste.take()
        {
            bytes.extend(PASTE_START);
            bytes.extend(paste);
        }
        if !self.holds_paste() {
            bytes.extend(std::mem::take(&mut self.pending));
            self.pending_since = None;
        }
        bytes
    }

    /// How much of a paste begun at the lock has been dropped, and since
    /// when, while it waits for its end.
    pub fn discarding(&self) -> Option<(u64, Instant)> {
        if self.paste.is_some() && self.dropping && self.lock_drop {
            return self.dropped_since.map(|since| (self.dropped, since));
        }
        None
    }

    /// Whether a paste under way is the dashboard's to keep or to drop: its
    /// rest must not reach a tab.
    pub fn holds_paste(&self) -> bool {
        (self.paste.is_some() && (self.dropping || self.kept))
            || ((self.drop_opener || self.keep_opener) && self.opener_pending())
    }

    /// Drops what `bytes`, input that was meant for a tab and will not
    /// reach it, leave unfinished: the rest of a paste they begin is
    /// dropped too, never decoded as keys.
    pub fn drop_unfinished(&mut self, bytes: &[u8], now: Instant) {
        match handoff_state(bytes) {
            0 => {}
            state @ 1..10 => self.drop_paste_under_way(usize::from(state - 1), false),
            state => self.drop_opener_under_way(usize::from(state - 10), false, now),
        }
    }

    /// Marks the paste under way, or an opener of three bytes or more in
    /// `pending`, as begun while the lock is shown. A lone Escape is left
    /// alone: it is a key at the lock.
    pub fn mark_at_lock(&mut self) {
        // One dropped since before is not the lock's. A lone Escape is
        // still the lock's Esc should nothing follow it, but an opener it
        // turns out to begin is the lock's.
        if (self.paste.is_some() && !self.dropping) || (self.opener_pending() && !self.drop_opener)
        {
            self.at_lock = true;
        }
    }

    /// Whether `pending` holds three bytes or more of a paste's opener.
    fn long_opener_pending(&self) -> bool {
        self.pending.len() >= 3 && self.opener_pending()
    }

    /// The paste or opener under way, as a tab shares it (see
    /// `handoff_state`).
    pub fn unfinished_state(&self) -> u8 {
        match &self.paste {
            // At most five bytes of a six-byte marker.
            Some(paste) => 1 + end_marker_matched(paste) as u8,
            None => self
                .trailing_opener()
                .map_or(0, |at| 10 + (self.pending.len() - at) as u8),
        }
    }

    /// Where the start of a paste's opener that `pending` ends in begins,
    /// such as an Escape after unfinished text.
    fn trailing_opener(&self) -> Option<usize> {
        self.pending
            .iter()
            .rposition(|&byte| byte == 0x1b)
            .filter(|&at| PASTE_START.starts_with(&self.pending[at..]))
    }

    /// A decoder that drops every paste, to follow where input meant for
    /// a tab ends (see `follow`).
    /// Keeps `event` to be taken, unless nothing is kept.
    fn emit(&mut self, mut event: Event) {
        if self.drop_all {
            if let Event::Paste(text) = &mut event {
                text.zeroize();
            }
            return;
        }
        self.events.push(event);
    }

    pub fn follower() -> Self {
        let mut decoder = Self::default();
        decoder.drop_all = true;
        decoder
    }

    /// Whether a paste or a sequence is under way.
    pub fn under_way(&self) -> bool {
        self.paste.is_some() || !self.pending.is_empty()
    }

    /// Whether a paste, or its opener past a lone Escape, is under way.
    pub fn paste_begun(&self) -> bool {
        self.paste.is_some() || (self.pending.len() >= 2 && self.opener_pending())
    }

    /// Reads `bytes` up to where the paste or the sequence under way ends,
    /// and says how many it took: all of them if it goes on past them.
    /// What it decodes is wiped.
    pub fn follow(&mut self, bytes: &[u8], now: Instant) -> usize {
        // A lone Escape that waited long enough is a key, and ends here.
        if self.paste.is_none() {
            self.expire(now);
        }
        let mut taken = 0;
        while taken < bytes.len() && self.under_way() {
            self.feed(&bytes[taken..=taken], now);
            taken += 1;
        }
        self.clear_events();
        taken
    }

    /// Keeps of `pending` only the start of a paste's opener it ends in,
    /// such as an Escape after unfinished text, and wipes the rest: what is
    /// dropped must not swallow the paste that Escape opens.
    fn keep_trailing_opener(&mut self) {
        match self.trailing_opener() {
            Some(0) => {}
            Some(at) => {
                self.overflow = false;
                self.pending_c1 = false;
                self.pending[..at].zeroize();
                self.pending.drain(..at);
                self.pending_since = Some(Instant::now());
            }
            None => {
                self.pending.zeroize();
                self.pending.clear();
                self.pending_since = None;
            }
        }
    }

    /// Whether `pending` may be the start of a paste's opening marker.
    fn opener_pending(&self) -> bool {
        !self.pending.is_empty() && PASTE_START.starts_with(&self.pending)
    }

    /// Makes the paste under way, or the one that `pending` may open, the
    /// dashboard's.
    pub fn keep_paste(&mut self) {
        if self.paste.is_some() {
            self.kept |= !self.dropping;
        } else if self.opener_pending() && !self.drop_opener {
            self.keep_opener = true;
        }
    }

    /// Whether the paste under way, or the one `pending` may open, is the
    /// dashboard's to keep.
    pub fn paste_kept(&self) -> bool {
        (self.paste.is_some() && self.kept) || (self.keep_opener && self.opener_pending())
    }

    /// Drops the paste under way, or the one `pending` may open, up to its
    /// end.
    pub fn drop_paste(&mut self) {
        self.drop_paste_for(false);
    }

    /// Drops the paste under way, or the one `pending` may open, as one
    /// begun at the lock: to its end, however late.
    pub fn drop_paste_at_lock(&mut self) {
        self.drop_paste_for(true);
    }

    fn drop_paste_for(&mut self, lock: bool) {
        if self.paste.is_none() && !self.opener_pending() {
            self.keep_trailing_opener();
        }
        // What was dropped before, for another reason, keeps that reason:
        // it gives up once it stops, lock or not.
        let new = match &self.paste {
            Some(_) => !self.dropping,
            None => self.opener_pending() && !self.drop_opener,
        };
        if lock && new {
            self.lock_drop = true;
        }
        if let Some(paste) = &self.paste {
            let matched = end_marker_matched(paste);
            // A small buffer from here on: the large one is wiped once.
            let tail = paste[paste.len() - matched..].to_vec();
            if let Some(mut old) = self.paste.replace(tail) {
                old.zeroize();
            }
            if !self.dropping {
                self.dropped_since = Some(Instant::now());
            }
            self.dropping = true;
            self.kept = false;
        } else if self.opener_pending() {
            self.drop_opener = true;
            self.keep_opener = false;
        }
    }

    /// Wipes the decoded events before they go: a paste among them may
    /// hold a password.
    /// Drops the events decoded and not yet taken.
    pub fn clear_events(&mut self) {
        for event in &mut self.events {
            if let Event::Paste(text) = event {
                text.zeroize();
            }
            *event = WIPED;
        }
        std::hint::black_box(&self.events);
        self.events.clear();
        self.head = 0;
    }

    /// Drops every key and paste decoded, what has begun, and the rest of
    /// a paste under way, up to its end. The start of a paste's opening
    /// marker is kept, to drop the paste it opens.
    pub fn discard(&mut self) {
        self.clear_events();
        self.keep_trailing_opener();
        // Only what began at the lock is dropped however late it ends.
        self.drop_paste_for(self.at_lock);
    }

    /// As `discard`, for what began at the lock.
    pub fn discard_at_lock(&mut self) {
        self.clear_events();
        self.keep_trailing_opener();
        self.drop_paste_at_lock();
    }

    /// Whether a paste outgrew the limit, and was dropped, since last asked.
    pub fn take_too_large(&mut self) -> bool {
        std::mem::take(&mut self.too_large)
    }

    /// Takes up the start of a paste's opening marker that a tab had read
    /// when it stopped: the paste it opens is dropped.
    pub fn drop_opener_under_way(&mut self, len: usize, lock: bool, now: Instant) {
        self.lock_drop = lock;
        self.pending.clear();
        self.pending
            .extend(&PASTE_START[..len.min(PASTE_START.len() - 1)]);
        self.pending_since = Some(now);
        self.drop_opener = true;
        self.keep_opener = false;
    }

    /// Takes up a paste that a tab was reading when it stopped, with
    /// `matched` bytes of its closing marker read: its rest is dropped,
    /// never decoded as keys.
    pub fn drop_paste_under_way(&mut self, matched: usize, lock: bool) {
        self.lock_drop = lock;
        self.pending.clear();
        self.pending_since = None;
        self.drop_opener = false;
        self.keep_opener = false;
        self.paste = Some(PASTE_END[..matched.min(PASTE_END.len() - 1)].to_vec());
        self.paste_bytes = 0;
        self.paste_since = Some(Instant::now());
        self.dropped_since = Some(Instant::now());
        self.dropping = true;
        self.kept = false;
    }
}

/// What a taken or cleared event slot holds instead: a character, so the
/// whole of a key's character is written over.
const WIPED: Event = Event::Key(KeyEvent::new(KeyCode::Char('\0'), KeyModifiers::NONE));

impl Drop for Decoder {
    fn drop(&mut self) {
        self.pending.zeroize();
        if let Some(paste) = &mut self.paste {
            paste.zeroize();
        }
        self.clear_events();
    }
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

fn parse(bytes: &[u8]) -> Parsed {
    match bytes {
        [] => Parsed::Incomplete,
        [0x1b] => Parsed::Incomplete,
        [0x1b, b'[', ..] => parse_csi(bytes),
        [0x1b, b'O'] => Parsed::Incomplete,
        // A fresh Escape starts a sequence of its own.
        [0x1b, b'O', 0x1b, ..] => Parsed::Done {
            event: None,
            len: 2,
        },
        [0x1b, b'O', last, ..] => Parsed::Done {
            event: ss3(*last),
            len: 3,
        },
        [0x1b, b']' | b'P' | b'_' | b'^', ..] => parse_string(bytes),
        // Escape typed twice: the first is the key.
        [0x1b, 0x1b, ..] => Parsed::Done {
            event: Some(key(KeyCode::Esc, KeyModifiers::NONE)),
            len: 1,
        },
        [0x1b, rest @ ..] => match parse_plain(rest) {
            Parsed::Done {
                event: Some(Event::Key(mut key)),
                len,
            } => {
                key.modifiers |= KeyModifiers::ALT;
                Parsed::Done {
                    event: Some(Event::Key(key)),
                    len: len + 1,
                }
            }
            Parsed::Done { len, .. } => Parsed::Done {
                event: None,
                len: len + 1,
            },
            other => other,
        },
        _ => parse_plain(bytes),
    }
}

/// One key that is not a sequence, as crossterm decodes it in raw mode.
fn parse_plain(bytes: &[u8]) -> Parsed {
    let none = KeyModifiers::NONE;
    let control = KeyModifiers::CONTROL;
    let one = |event| Parsed::Done {
        event: Some(event),
        len: 1,
    };
    match bytes[0] {
        b'\r' => one(key(KeyCode::Enter, none)),
        b'\t' => one(key(KeyCode::Tab, none)),
        0x7f => one(key(KeyCode::Backspace, none)),
        0x00 => one(key(KeyCode::Char(' '), control)),
        byte @ 0x01..=0x1a => one(key(KeyCode::Char(char::from(byte - 1 + b'a')), control)),
        byte @ 0x1c..=0x1f => one(key(KeyCode::Char(char::from(byte - 0x1c + b'4')), control)),
        0x1b => one(key(KeyCode::Esc, none)),
        first => {
            let len = match first {
                0x00..=0x7f => 1,
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => {
                    return Parsed::Done {
                        event: None,
                        len: 1,
                    };
                }
            };
            if bytes.len() < len {
                return Parsed::Incomplete;
            }
            match std::str::from_utf8(&bytes[..len])
                .ok()
                .and_then(|text| text.chars().next())
            {
                Some(c) => {
                    let modifiers = if c.is_uppercase() {
                        KeyModifiers::SHIFT
                    } else {
                        none
                    };
                    Parsed::Done {
                        event: Some(key(KeyCode::Char(c), modifiers)),
                        len,
                    }
                }
                None => Parsed::Done {
                    event: None,
                    len: 1,
                },
            }
        }
    }
}

/// An OSC, DCS, APC or PM string, up to BEL or ST: always a reply.
fn parse_string(bytes: &[u8]) -> Parsed {
    for at in 2..bytes.len() {
        if bytes[at] == 0x07 {
            return Parsed::Done {
                event: None,
                len: at + 1,
            };
        }
        // `ESC \`, or the eight-bit string terminator, raw after a byte that
        // cannot have begun a character, or encoded in UTF-8.
        if (bytes[at] == b'\\' && bytes[at - 1] == 0x1b)
            || (bytes[at] == 0x9c && (bytes[at - 1] < 0x80 || bytes[at - 1] == 0xc2))
        {
            return Parsed::Done {
                event: None,
                len: at + 1,
            };
        }
        // Escape and anything but `\` ends the text there: a sequence of
        // its own starts, maybe a paste's opener.
        if bytes[at - 1] == 0x1b && at > 2 {
            return Parsed::Done {
                event: None,
                len: at - 1,
            };
        }
    }
    Parsed::Incomplete
}

fn parse_csi(bytes: &[u8]) -> Parsed {
    // A fresh Escape before the final byte starts a sequence of its own:
    // the unfinished one is dropped, and the new one, maybe a paste's
    // opener, is read whole.
    if let Some(at) = bytes[2..].iter().position(|&byte| byte == 0x1b)
        && !bytes[2..2 + at]
            .iter()
            .any(|byte| (0x40..=0x7e).contains(byte))
        && bytes.get(2) != Some(&b'M')
    {
        return Parsed::Done {
            event: None,
            len: 2 + at,
        };
    }
    // A legacy mouse report: three raw bytes follow `ESC [ M`.
    if bytes.get(2) == Some(&b'M') {
        if let Some(at) = bytes[3..bytes.len().min(6)]
            .iter()
            .position(|&byte| byte == 0x1b)
        {
            return Parsed::Done {
                event: None,
                len: 3 + at,
            };
        }
        return if bytes.len() < 6 {
            Parsed::Incomplete
        } else {
            Parsed::Done {
                event: wheel(u16::from(bytes[3]).saturating_sub(32)),
                len: 6,
            }
        };
    }
    let Some(end) = bytes[2..]
        .iter()
        .position(|byte| (0x40..=0x7e).contains(byte))
        .map(|at| at + 2)
    else {
        return Parsed::Incomplete;
    };
    let len = end + 1;
    let params = &bytes[2..end];
    let last = bytes[end];
    if params == b"200" && last == b'~' {
        return Parsed::PasteStart { len };
    }
    Parsed::Done {
        event: csi(params, last),
        len,
    }
}

/// The key a control sequence stands for, or nothing for replies the
/// terminal sends by itself (mouse, cursor position, focus, attributes)
/// and anything else the dashboard has no use for.
fn csi(params: &[u8], last: u8) -> Option<Event> {
    // An SGR mouse report: only a turn of the wheel means something.
    if let Some(report) = params.strip_prefix(b"<") {
        let button = std::str::from_utf8(report).ok()?.split(';').next()?;
        return if last == b'M' {
            wheel(button.parse().ok()?)
        } else {
            None
        };
    }
    if matches!(params.first(), Some(b'?' | b'>' | b'=')) {
        return None;
    }
    let text = std::str::from_utf8(params).ok()?;
    let mut numbers = text.split(';');
    let first: u16 = match numbers.next() {
        Some("") | None => 1,
        Some(number) => number.parse().ok()?,
    };
    let modifiers = match numbers.next() {
        Some(number) => modifiers(number.parse().ok()?),
        None => KeyModifiers::NONE,
    };
    let code = match last {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'Z' => return Some(key(KeyCode::BackTab, KeyModifiers::SHIFT)),
        b'P' => KeyCode::F(1),
        b'Q' => KeyCode::F(2),
        b'S' => KeyCode::F(4),
        b'~' => match first {
            1 | 7 => KeyCode::Home,
            2 => KeyCode::Insert,
            3 => KeyCode::Delete,
            4 | 8 => KeyCode::End,
            5 => KeyCode::PageUp,
            6 => KeyCode::PageDown,
            11..=15 => KeyCode::F(u8::try_from(first - 10).ok()?),
            17..=21 => KeyCode::F(u8::try_from(first - 11).ok()?),
            23 | 24 => KeyCode::F(u8::try_from(first - 12).ok()?),
            _ => return None,
        },
        // `R` is also a cursor position; mouse, focus and the rest are
        // replies.
        _ => return None,
    };
    Some(key(code, modifiers))
}

/// A turn of the wheel, whatever modifier is held, as a mouse event and not
/// a key: only the server list acts on it, so it never reaches a tab as an
/// arrow. Other buttons mean nothing here.
fn wheel(button: u16) -> Option<Event> {
    // Bits 2 to 4 are Shift, Alt and Control.
    let kind = match button & !0b1_1100 {
        64 => MouseEventKind::ScrollUp,
        65 => MouseEventKind::ScrollDown,
        _ => return None,
    };
    Some(Event::Mouse(MouseEvent {
        kind,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    }))
}

fn ss3(last: u8) -> Option<Event> {
    let code = match last {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P' => KeyCode::F(1),
        b'Q' => KeyCode::F(2),
        b'R' => KeyCode::F(3),
        b'S' => KeyCode::F(4),
        _ => return None,
    };
    Some(key(code, KeyModifiers::NONE))
}

/// The modifiers in a sequence's parameter: one more than a bit mask of
/// Shift (1), Alt (2) and Control (4).
fn modifiers(number: u8) -> KeyModifiers {
    let bits = number.saturating_sub(1);
    let mut modifiers = KeyModifiers::NONE;
    if bits & 1 != 0 {
        modifiers |= KeyModifiers::SHIFT;
    }
    if bits & 2 != 0 {
        modifiers |= KeyModifiers::ALT;
    }
    if bits & 4 != 0 {
        modifiers |= KeyModifiers::CONTROL;
    }
    modifiers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Event> {
        let mut decoder = Decoder::default();
        decoder.feed(bytes, Instant::now());
        std::iter::from_fn(|| decoder.next()).collect()
    }

    fn keys(codes: &[(KeyCode, KeyModifiers)]) -> Vec<Event> {
        codes
            .iter()
            .map(|&(code, modifiers)| key(code, modifiers))
            .collect()
    }

    #[test]
    fn keys_decode_as_crossterm_decodes_them() {
        let none = KeyModifiers::NONE;
        let control = KeyModifiers::CONTROL;
        assert_eq!(
            decode(b"aZ\r\t\x7f\x02\x03\x00"),
            keys(&[
                (KeyCode::Char('a'), none),
                (KeyCode::Char('Z'), KeyModifiers::SHIFT),
                (KeyCode::Enter, none),
                (KeyCode::Tab, none),
                (KeyCode::Backspace, none),
                (KeyCode::Char('b'), control),
                (KeyCode::Char('c'), control),
                (KeyCode::Char(' '), control),
            ])
        );
        assert_eq!(decode("é".as_bytes()), keys(&[(KeyCode::Char('é'), none)]));
        assert_eq!(
            decode(b"\x1b[A\x1bOB\x1b[1;5C\x1b[3~\x1b[5~\x1b[15~\x1b[Z\x1bx"),
            keys(&[
                (KeyCode::Up, none),
                (KeyCode::Down, none),
                (KeyCode::Right, control),
                (KeyCode::Delete, none),
                (KeyCode::PageUp, none),
                (KeyCode::F(5), none),
                (KeyCode::BackTab, KeyModifiers::SHIFT),
                (KeyCode::Char('x'), KeyModifiers::ALT),
            ])
        );
    }

    #[test]
    fn replies_the_terminal_sends_by_itself_are_no_keys() {
        assert_eq!(
            decode(b"\x1b[12;40R\x1b[?1;2c\x1b[<0;3;4M\x1b[M #!\x1b[I\x1b]11;rgb:0/0/0\x07q"),
            keys(&[(KeyCode::Char('q'), KeyModifiers::NONE)])
        );
    }

    #[test]
    fn a_paste_is_one_event_whatever_reads_split_it() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"x\x1b[20", now);
        decoder.feed(b"0~echo hi ", now);
        assert_eq!(decoder.escape_deadline(), Some(now + PASTE_STALL));
        decoder.feed(b"~\r\x1b[20", now);
        decoder.feed(b"1~y", now);
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(
            events,
            vec![
                key(KeyCode::Char('x'), KeyModifiers::NONE),
                Event::Paste("echo hi ~\r".into()),
                key(KeyCode::Char('y'), KeyModifiers::NONE),
            ]
        );
    }

    #[test]
    fn a_lone_escape_is_the_key_once_nothing_follows() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b", now);
        assert!(decoder.next().is_none());
        decoder.expire(now);
        assert!(decoder.next().is_none(), "too early");
        decoder.expire(now + ESCAPE_WAIT);
        assert_eq!(decoder.next(), Some(key(KeyCode::Esc, KeyModifiers::NONE)));
        // `ESC [` may begin a paste's opener: it waits as a paste would.
        decoder.feed(b"\x1b[", now);
        decoder.expire(now + ESCAPE_WAIT);
        assert!(decoder.next().is_none());
        decoder.feed(b"200~x\x1b[201~", now + PASTE_STALL / 2);
        assert_eq!(decoder.next(), Some(Event::Paste("x".into())));
        decoder.feed(b"\x1b[", now);
        decoder.expire(now + PASTE_STALL);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('['), KeyModifiers::ALT))
        );
    }

    #[test]
    fn what_has_begun_goes_to_a_tab_as_the_terminal_sent_it() {
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~first half", Instant::now());
        assert_eq!(decoder.take_unfinished(), b"\x1b[200~first half");
        assert!(decoder.take_unfinished().is_empty());
        decoder.feed(b"\x1b[1;", Instant::now());
        assert_eq!(decoder.take_unfinished(), b"\x1b[1;");
    }

    #[test]
    fn a_discarded_paste_is_dropped_up_to_its_end() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"a\x1b[200~echo bad", now);
        decoder.discard();
        assert!(decoder.holds_paste());
        decoder.feed(b" more\r\x1b[201~b", now);
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(events, vec![key(KeyCode::Char('b'), KeyModifiers::NONE)]);
        // Nothing is handed to a tab from a paste being dropped.
        decoder.feed(b"\x1b[200~x", now);
        decoder.discard();
        assert!(decoder.take_unfinished().is_empty());
        // A paste another reader stopped in the middle of: the rest goes.
        decoder.drop_paste_under_way(0, true);
        decoder.feed(b"q\r\x1b[201~w", now);
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(events, vec![key(KeyCode::Char('w'), KeyModifiers::NONE)]);
    }

    #[test]
    fn a_paste_is_dropped_whatever_byte_of_a_marker_the_discard_falls_on() {
        // From the paste's first byte on: a discard before it drops nothing
        // of what comes later.
        let whole = b"k\x1b[200~secret\r\x1b[201~w";
        for at in 2..whole.len() - 1 {
            let mut decoder = Decoder::default();
            let now = Instant::now();
            decoder.feed(&whole[..at], now);
            decoder.discard();
            decoder.feed(&whole[at..], now);
            let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
            assert_eq!(
                events,
                vec![key(KeyCode::Char('w'), KeyModifiers::NONE)],
                "split at {at}"
            );
            assert!(decoder.take_unfinished().is_empty(), "split at {at}");
        }
    }

    #[test]
    fn a_tab_that_stopped_inside_a_closing_marker_hands_over_what_it_read() {
        for matched in 0..PASTE_END.len() {
            let mut decoder = Decoder::default();
            decoder.drop_paste_under_way(matched, true);
            decoder.feed(&PASTE_END[matched..], Instant::now());
            decoder.feed(b"w", Instant::now());
            assert_eq!(
                decoder.next(),
                Some(key(KeyCode::Char('w'), KeyModifiers::NONE)),
                "matched {matched}"
            );
        }
        assert_eq!(end_marker_matched(b"text\x1b[20"), 4);
        assert_eq!(end_marker_matched(b"text"), 0);
    }

    #[test]
    fn the_start_of_an_opener_waits_long_for_its_rest() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b[20", now);
        decoder.expire(now + ESCAPE_WAIT * 2);
        decoder.feed(b"0~text\x1b[201~", now);
        assert_eq!(decoder.next(), Some(Event::Paste("text".into())));
    }

    #[test]
    fn a_kept_paste_is_never_handed_to_a_tab() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b[200~8080", now);
        decoder.keep_paste();
        assert!(decoder.holds_paste());
        assert!(decoder.take_unfinished().is_empty());
        decoder.feed(b"\x1b[201~", now);
        assert_eq!(decoder.next(), Some(Event::Paste("8080".into())));
        decoder.feed(b"\x1b[200~ls", now);
        decoder.keep_paste();
        decoder.drop_paste();
        decoder.feed(b"\r\x1b[201~", now);
        assert!(decoder.next().is_none());
    }

    #[test]
    fn a_paste_that_stopped_is_dropped_and_keys_count_again() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b[200~half a paste", now);
        decoder.feed(b"more", now + PASTE_STALL / 2);
        decoder.expire(now + PASTE_STALL);
        assert!(decoder.holds_paste() || decoder.escape_deadline() > Some(now + PASTE_STALL));
        decoder.expire(now + PASTE_STALL / 2 + PASTE_STALL);
        decoder.feed(b"q", now + PASTE_STALL * 2);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('q'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn the_start_of_an_opener_is_held_when_kept_or_dropped() {
        let now = Instant::now();
        // Dropped at the lock: no tab opens, and the paste goes.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[20", now);
        decoder.discard();
        assert!(decoder.holds_paste());
        assert!(decoder.take_unfinished().is_empty());
        decoder.feed(b"0~secret\x1b[201~w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        // Begun while a number waited: the dashboard's, then dropped when
        // the number opened its tab first.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[2", now);
        decoder.keep_paste();
        assert!(decoder.paste_kept() && decoder.holds_paste());
        assert!(decoder.take_unfinished().is_empty());
        decoder.drop_paste();
        decoder.feed(b"00~ls\r\x1b[201~", now);
        assert!(decoder.next().is_none());
        // Kept, it reaches the dashboard whole.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[20", now);
        decoder.keep_paste();
        decoder.feed(b"0~8080\x1b[201~", now);
        assert_eq!(decoder.next(), Some(Event::Paste("8080".into())));
        // An arrow key that began like an opener is a key again.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[", now);
        decoder.discard();
        decoder.feed(b"A", now);
        assert!(!decoder.holds_paste());
        assert_eq!(decoder.next(), Some(key(KeyCode::Up, KeyModifiers::NONE)));
    }

    #[test]
    fn a_tab_that_stopped_inside_an_opening_marker_hands_over_what_it_read() {
        for len in 1..PASTE_START.len() {
            let mut decoder = Decoder::default();
            decoder.drop_opener_under_way(len, true, Instant::now());
            assert!(decoder.holds_paste(), "len {len}");
            decoder.feed(&PASTE_START[len..], Instant::now());
            decoder.feed(b"secret\r\x1b[201~w", Instant::now());
            assert_eq!(
                decoder.next(),
                Some(key(KeyCode::Char('w'), KeyModifiers::NONE)),
                "len {len}"
            );
        }
    }

    #[test]
    fn a_paste_begun_at_the_lock_is_dropped_however_late_its_end() {
        let mut decoder = Decoder::default();
        let now = Instant::now();
        decoder.feed(b"\x1b[200~secret", now);
        decoder.mark_at_lock();
        decoder.discard();
        assert!(decoder.escape_deadline().is_none());
        decoder.expire(now + PASTE_STALL * 100);
        decoder.feed(b" and more typed keys", now + PASTE_STALL * 100);
        let (dropped, _) = decoder.discarding().unwrap();
        assert_eq!(dropped, " and more typed keys".len() as u64);
        assert!(decoder.next().is_none());
        decoder.feed(b"\x1b[201~w", now + PASTE_STALL * 101);
        assert!(decoder.discarding().is_none());
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        // Also from an opener that had begun.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[20", now);
        decoder.mark_at_lock();
        decoder.discard();
        assert!(decoder.escape_deadline().is_none());
        decoder.expire(now + PASTE_STALL * 100);
        decoder.feed(b"0~x", now);
        assert!(decoder.discarding().is_some());
    }

    #[test]
    fn only_what_began_at_the_lock_is_dropped_however_late() {
        let now = Instant::now();
        // Left by a tab that did not lock: given up once it stops.
        let mut decoder = Decoder::default();
        decoder.drop_paste_under_way(0, false);
        assert!(decoder.discarding().is_none());
        assert!(decoder.escape_deadline().is_some());
        decoder.expire(Instant::now() + PASTE_STALL);
        decoder.feed(b"q", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('q'), KeyModifiers::NONE))
        );
        // Dropped when a number opened its tab first: the same.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~x", now);
        decoder.keep_paste();
        decoder.drop_paste();
        assert!(decoder.escape_deadline().is_some());
        // Dropped while the password is checked: to its end.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[", now);
        decoder.drop_paste_at_lock();
        assert!(decoder.escape_deadline().is_none());
        decoder.expire(now + PASTE_STALL * 10);
        decoder.feed(b"200~secret", now);
        assert!(decoder.discarding().is_some());
        decoder.feed(b"\x1b[201~w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn what_was_dropped_for_another_reason_still_gives_up_at_the_lock() {
        let now = Instant::now();
        // Given up by a tab number, then the lock comes within the stall.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~x", now);
        decoder.keep_paste();
        decoder.drop_paste();
        decoder.discard();
        assert!(decoder.discarding().is_none());
        assert!(decoder.escape_deadline().is_some());
        // An opener a tab switch handed over waits as long as a paste.
        let mut decoder = Decoder::default();
        decoder.drop_opener_under_way(2, false, now);
        assert_eq!(decoder.escape_deadline(), Some(now + PASTE_STALL));
        decoder.expire(now + ESCAPE_WAIT * 2);
        decoder.feed(b"200~secret\x1b[201~w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        decoder.discard();
        let mut decoder = Decoder::default();
        decoder.drop_opener_under_way(3, false, now);
        decoder.discard();
        assert_eq!(decoder.escape_deadline(), Some(now + PASTE_STALL));
    }

    #[test]
    fn an_opener_that_advances_waits_anew() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.drop_opener_under_way(3, false, now);
        let step = PASTE_STALL * 3 / 4;
        decoder.feed(b"0", now + step);
        decoder.expire(now + step * 2);
        decoder.feed(b"0~secret\x1b[201~w", now + step * 2);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn a_fresh_escape_starts_over_an_opener_held_at_the_lock() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[", now);
        decoder.drop_paste_at_lock();
        // An independent paste after the unlock: read whole, not as keys.
        decoder.feed(b"\x1b[200~ls\x1b[201~", now);
        assert_eq!(decoder.next(), Some(Event::Paste("ls".into())));
        assert!(decoder.next().is_none());
    }

    #[test]
    fn a_fresh_escape_waits_from_its_own_arrival() {
        let then = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[", then);
        decoder.drop_paste_at_lock();
        let now = then + ESCAPE_WAIT * 10;
        decoder.feed(b"\x1b", now);
        decoder.expire(now);
        decoder.feed(b"[200~ls\x1b[201~", now);
        assert_eq!(decoder.next(), Some(Event::Paste("ls".into())));
    }

    #[test]
    fn a_paste_begun_at_the_lock_that_stops_is_dropped_to_its_end() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~half", now);
        decoder.mark_at_lock();
        decoder.expire(now + PASTE_STALL * 2);
        assert!(decoder.discarding().is_some());
        decoder.feed(b" rest", now + PASTE_STALL * 10);
        decoder.feed(b"\x1b[201~w", now + PASTE_STALL * 10);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        // A lone Escape at the lock stays a key.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b", now);
        decoder.mark_at_lock();
        decoder.expire(now + ESCAPE_WAIT);
        assert_eq!(decoder.next(), Some(key(KeyCode::Esc, KeyModifiers::NONE)));
    }

    #[test]
    fn what_is_handed_to_a_tab_is_shared_until_it_reads_it() {
        assert_eq!(handoff_state(b"\x1b[200~ab\x1b[20"), 1 + 4);
        assert_eq!(handoff_state(b"ls\x1b[2"), 13);
        assert_eq!(handoff_state(b"\x1b[1;"), 0);
        assert_eq!(handoff_state(b"\x1b[200~ab\x1b[201~cd"), 0);
        // What will not reach its tab leaves its paste dropped here.
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.drop_unfinished(b"x\x1b[200~secret", now);
        decoder.feed(b" rest\x1b[201~w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn taken_keys_are_written_over_and_ss3_starts_over_on_escape() {
        let mut decoder = Decoder::default();
        decoder.feed(b"pw", Instant::now());
        decoder.next();
        assert_eq!(decoder.events[0], WIPED);
        decoder.feed(b"\x1bO\x1b[200~ls\x1b[201~", Instant::now());
        let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
        assert_eq!(events.last(), Some(&Event::Paste("ls".into())));
    }

    #[test]
    fn the_wheel_moves_the_selection_and_other_mouse_reports_mean_nothing() {
        let (up, down) = (MouseEventKind::ScrollUp, MouseEventKind::ScrollDown);
        let scroll = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE,
            })
        };
        // SGR reports, one with Control held, then the legacy encoding.
        assert_eq!(
            decode(b"\x1b[<64;10;5M\x1b[<65;10;5M\x1b[<80;1;1M\x1b[M`!!\x1b[Ma!!"),
            [up, down, up, up, down].map(scroll).to_vec()
        );
        // Clicks, releases and motion are not keys.
        assert_eq!(
            decode(b"\x1b[<0;3;4M\x1b[<0;3;4m\x1b[<35;3;4M\x1b[<64;3;4m\x1b[M !!\x1b[MC!!"),
            vec![]
        );
        // A report split across reads is still one turn of the wheel.
        for report in [&b"\x1b[<65;10;5M"[..], b"\x1b[Ma!!"] {
            for at in 1..report.len() {
                let now = Instant::now();
                let mut decoder = Decoder::default();
                decoder.feed(&report[..at], now);
                decoder.feed(&report[at..], now);
                assert_eq!(decoder.next(), Some(scroll(down)), "{at}");
                assert_eq!(decoder.next(), None);
            }
        }
    }

    #[test]
    fn a_fresh_escape_ends_unfinished_text_and_mouse_reports() {
        for start in [&b"\x1b]11;rgb"[..], b"\x1bPq", b"\x1b[M "] {
            let mut decoder = Decoder::default();
            decoder.feed(start, Instant::now());
            decoder.feed(b"\x1b[200~ls\x1b[201~", Instant::now());
            let events: Vec<_> = std::iter::from_fn(|| decoder.next()).collect();
            assert_eq!(events, vec![Event::Paste("ls".into())], "{start:?}");
        }
        // A string's own terminator still ends it.
        assert_eq!(
            decode(b"\x1b]0;title\x1b\\q"),
            keys(&[(KeyCode::Char('q'), KeyModifiers::NONE)])
        );
    }

    #[test]
    fn an_escape_left_after_unfinished_text_opens_a_paste_that_is_dropped() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b]11;rgb\x1b", now);
        decoder.discard();
        decoder.feed(b"[200~secret\x1b[201~w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn eight_bit_replies_are_no_keys() {
        for reply in [&b"\x9b24;80R"[..], b"\xc2\x9b0n", b"\x9d11;rgb:0/0/0\x9c"] {
            assert_eq!(
                decode(&[reply, b"q"].concat()),
                keys(&[(KeyCode::Char('q'), KeyModifiers::NONE)]),
                "{reply:?}"
            );
        }
        // An accented letter whose UTF-8 carries such a byte stays a letter.
        assert_eq!(
            decode("ě".as_bytes()),
            keys(&[(KeyCode::Char('ě'), KeyModifiers::NONE)])
        );
    }

    #[test]
    fn an_escape_after_unfinished_text_is_kept_while_the_password_is_checked() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b]11;rgb\x1b", now);
        decoder.drop_paste_at_lock();
        // Its rest comes while it waits, as for any paste.
        decoder.expire(now + PASTE_STALL / 2);
        decoder.feed(b"[200~secret\x1b[201~w", now + PASTE_STALL / 2);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn input_for_a_tab_is_followed_to_the_end_of_its_paste() {
        let now = Instant::now();
        let mut reader = Decoder::follower();
        reader.feed(b"\x1b[200~par", now);
        assert_eq!(reader.follow(b"tial\x1b[201~qx", now), 10);
        // Nothing under way: nothing taken.
        assert_eq!(reader.follow(b"q", now), 0);
        // A sequence under way that is no opener is read to its end too.
        let mut reader = Decoder::follower();
        reader.feed(b"\x1b[", now);
        assert_eq!(reader.follow(b"12;40Rq", now), 6);
        // An Escape after unfinished text may open a paste.
        let mut reader = Decoder::follower();
        assert_eq!(reader.follow(b"\x1b]11;rgb\x1b", now), 0);
        reader.feed(b"\x1b]11;rgb\x1b", now);
        assert_eq!(reader.unfinished_state(), 11);
        assert_eq!(handoff_state(b"\x1b]11;rgb\x1b"), 11);
        let mut decoder = Decoder::default();
        decoder.drop_unfinished(b"\x1b]11;rgb\x1b", now);
        decoder.feed(b"[200~secret\x1b[201~w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn an_eight_bit_paste_marker_opens_nothing() {
        assert_eq!(
            decode(b"\xc2\x9b200~ab\x9b201~"),
            keys(&[
                (KeyCode::Char('a'), KeyModifiers::NONE),
                (KeyCode::Char('b'), KeyModifiers::NONE)
            ])
        );
        // A letter whose UTF-8 holds the same byte stays in its paste.
        assert_eq!(
            decode("\x1b[200~ě201~\x1b[201~".as_bytes()),
            vec![Event::Paste("ě201~".into())]
        );
    }

    #[test]
    fn a_reply_arriving_in_parts_waits_from_its_last_byte() {
        let start = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b]11;rgb:", start);
        let later = start + ESCAPE_WAIT * 3;
        decoder.feed(b"0/0", later);
        decoder.expire(later + ESCAPE_WAIT / 2);
        decoder.feed(b"/0\x07w", later + ESCAPE_WAIT / 2);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        assert_eq!(decoder.next(), None);
    }

    #[test]
    fn a_reply_too_long_to_keep_is_still_no_keys() {
        let mut reply = b"\x1b]11;".to_vec();
        reply.extend(std::iter::repeat_n(b'q', SEQUENCE_LIMIT * 2));
        reply.extend(b"x\x07w");
        assert_eq!(
            decode(&reply),
            keys(&[(KeyCode::Char('w'), KeyModifiers::NONE)])
        );
    }

    #[test]
    fn an_eight_bit_reply_dropped_does_not_mark_the_next_paste() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x9d11;rgb", now);
        decoder.discard();
        decoder.feed(b"\x1b[200~secret\x1b[201~w", now);
        assert_eq!(decoder.next(), Some(Event::Paste("secret".into())));
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn a_follower_keeps_nothing_it_reads() {
        let mut reader = Decoder::follower();
        reader.feed(&vec![b'a'; 100_000], Instant::now());
        reader.feed(b"\x1b[200~secret\x1b[201~", Instant::now());
        assert!(reader.events.is_empty());
        assert_eq!(handoff_state(&vec![b'a'; 100_000]), 0);
    }

    #[test]
    fn only_a_paste_begun_at_the_lock_is_dropped_however_long_it_stops() {
        let now = Instant::now();
        // Begun before the lock: given up once it stops.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~secret", now);
        decoder.discard();
        decoder.expire(now + PASTE_STALL * 2);
        decoder.feed(b"w", now + PASTE_STALL * 2);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        // Begun at the lock and past the size limit: dropped to its end.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~", now);
        decoder.mark_at_lock();
        decoder.feed(&vec![b'a'; PASTE_LIMIT + PASTE_END.len()], now);
        decoder.expire(now + PASTE_STALL * 2);
        decoder.expire(now + PASTE_STALL * 4);
        decoder.feed(b"late\x1b[201~w", now + PASTE_STALL * 4);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn what_was_dropped_before_the_lock_stays_given_up_and_size_is_told() {
        let now = Instant::now();
        // An opener dropped before the lock is not the lock's once marked.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[20", now);
        decoder.drop_paste();
        decoder.mark_at_lock();
        decoder.feed(b"0~x", now);
        decoder.expire(now + PASTE_STALL * 2);
        decoder.expire(now + PASTE_STALL * 4);
        decoder.feed(b"w", now + PASTE_STALL * 4);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        // Begun in what the drain at the lock reads: dropped to its end.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~sec", now);
        decoder.discard_at_lock();
        decoder.expire(now + PASTE_STALL * 10);
        decoder.feed(b"ret\x1b[201~w", now + PASTE_STALL * 10);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
        // A paste at the limit is one; past it, it is dropped and told.
        let mut decoder = Decoder::default();
        let mut paste = PASTE_START.to_vec();
        paste.extend(vec![b'a'; PASTE_LIMIT]);
        paste.extend(PASTE_END);
        decoder.feed(&paste, now);
        assert!(!decoder.take_too_large());
        assert!(matches!(decoder.next(), Some(Event::Paste(text)) if text.len() == PASTE_LIMIT));
        paste.insert(6, b'a');
        decoder.feed(&paste, now);
        assert!(decoder.take_too_large());
        assert_eq!(decoder.next(), None);
    }

    #[test]
    fn an_opener_waits_as_long_as_a_tab_waits_and_the_drain_owns_new_pastes() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[2", now);
        decoder.expire(now + PASTE_STALL * 3 / 4);
        decoder.feed(b"00~x\x1b[201~", now + PASTE_STALL * 3 / 4);
        assert_eq!(decoder.next(), Some(Event::Paste("x".into())));
        // A read at the lock that ends one paste and begins another: the
        // second is the lock's, dropped to its end however late.
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~first", now);
        decoder.discard();
        decoder.feed(b"\x1b[201~\x1b[200~second", now);
        decoder.discard_at_lock();
        decoder.expire(now + PASTE_STALL * 10);
        decoder.feed(b"late\x1b[201~w", now + PASTE_STALL * 10);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn a_reply_that_never_ends_is_looked_at_a_byte_at_a_time() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b]", now);
        for _ in 0..3 * SEQUENCE_LIMIT {
            decoder.feed(b"a", now);
            assert!(decoder.pending.len() <= SEQUENCE_LIMIT + 1);
        }
        assert!(decoder.pending.len() <= 4);
        decoder.feed(b"\x07w", now);
        assert_eq!(
            decoder.next(),
            Some(key(KeyCode::Char('w'), KeyModifiers::NONE))
        );
    }

    #[test]
    fn a_paste_too_large_at_the_lock_still_tells_how_much_it_dropped() {
        let now = Instant::now();
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b[200~", now);
        decoder.mark_at_lock();
        decoder.feed(&vec![b'a'; PASTE_LIMIT + 16], now);
        assert!(decoder.take_too_large());
        decoder.expire(now + PASTE_STALL * 2);
        assert!(decoder.discarding().is_some());
    }

    #[test]
    fn a_lone_escape_read_at_the_lock_is_dropped_as_a_key() {
        let now = Instant::now();
        for pending_at_unlock in [true, false] {
            let mut decoder = Decoder::default();
            decoder.feed(b"\x1b", now);
            if pending_at_unlock {
                decoder.discard();
            } else {
                decoder.discard_at_lock();
            }
            // It waits for an opener's rest as any paste would, not for good.
            assert_eq!(decoder.escape_deadline(), Some(now + PASTE_STALL));
            // A key after it is read by itself, never with Alt.
            decoder.feed(b"a", now);
            assert_eq!(
                decoder.next(),
                Some(key(KeyCode::Char('a'), KeyModifiers::NONE))
            );
            // Given up, it is nothing.
            decoder.feed(b"\x1b", now);
            decoder.discard_at_lock();
            decoder.expire(now + PASTE_STALL);
            assert_eq!(decoder.next(), None);
            assert!(!decoder.under_way());
        }
    }
}
