//! Reads the X11 clipboard, which Wayland desktops share with X11 programs
//! through XWayland. Only reading: putting something on it would need a
//! process that stays to hand it out. Runs blocking, off the runtime.
use super::ClipboardContent;
use crate::i18n;
use anyhow::{Context, Result, bail};
use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, WindowClass},
    },
    rust_connection::RustConnection,
};

/// Most bytes taken from the clipboard in one paste, every target tried
/// included.
const MAX_BYTES: usize = 256 << 20;
/// Most bytes of text pasted: more than any shell line needs.
const MAX_TEXT: usize = 16 << 20;
/// Bytes asked for in one read of the property, so that no single reply is
/// larger than this.
const PAGE_BYTES: u32 = 1 << 20;
/// How long the program that holds the clipboard may stay silent.
const QUIET: Duration = Duration::from_secs(3);
/// How long reading the clipboard may take in all, however steadily the
/// program that holds it trickles.
const TOTAL: Duration = Duration::from_secs(30);
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The targets looked for, in the order they are preferred.
const URI_LIST: &str = "text/uri-list";
const GNOME_FILES: &str = "x-special/gnome-copied-files";
const PNG: &str = "image/png";
/// Text in UTF-8; plain text is taken to be UTF-8, as desktops write it.
const UTF8_TEXT: [&str; 4] = [
    "UTF8_STRING",
    "text/plain;charset=utf-8",
    "text/plain;charset=UTF-8",
    "text/plain",
];
const LATIN1_TEXT: &str = "STRING";
const KNOWN: [&str; 8] = [
    URI_LIST,
    GNOME_FILES,
    PNG,
    UTF8_TEXT[0],
    UTF8_TEXT[1],
    UTF8_TEXT[2],
    UTF8_TEXT[3],
    LATIN1_TEXT,
];

/// What is on the clipboard: local files, else a PNG image, else text.
pub fn read() -> Result<ClipboardContent> {
    choose(&mut X11::connect()?)
}

/// The way to the program that holds the clipboard, one conversion at a
/// time.
trait Wire {
    /// Asks for the clipboard as `target`, into an empty property.
    fn request(&mut self, target: &str) -> Result<()>;
    /// The next event of interest, or an error once the program has been
    /// silent too long or the whole read has.
    fn next_event(&mut self) -> Result<Wait>;
    /// Up to `PAGE_BYTES` of the property, from `offset` bytes.
    fn page(&mut self, offset: u32) -> Result<Page>;
    fn delete(&mut self) -> Result<()>;
    /// Which of `KNOWN` a list of targets, as the clipboard gives it, holds.
    fn known_targets(&mut self, list: &[u8]) -> Result<Vec<&'static str>>;
}
#[derive(Debug, PartialEq)]
enum Wait {
    /// The conversion is done; `false` when the target was refused.
    Converted(bool),
    /// A new value was put in the property.
    NewValue,
    Other,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// The property does not exist.
    Missing,
    /// The data comes in pieces, each put in the property once it is
    /// emptied, until an empty one.
    Incremental,
    Data,
}
#[derive(Debug)]
struct Page {
    kind: Kind,
    bytes: Vec<u8>,
    /// Bytes left after these.
    after: u32,
}

fn choose(wire: &mut impl Wire) -> Result<ClipboardContent> {
    choose_within(wire, MAX_BYTES)
}
/// What is on the clipboard, reading at most `budget` bytes in all.
fn choose_within(wire: &mut impl Wire, mut budget: usize) -> Result<ClipboardContent> {
    let budget = &mut budget;
    let list = fetch(wire, "TARGETS", budget)?.unwrap_or_default();
    let targets = wire.known_targets(&list)?;
    let offered = |name: &str| targets.contains(&name);
    for (target, header) in [(URI_LIST, false), (GNOME_FILES, true)] {
        if offered(target)
            && let Some(list) = fetch(wire, target, budget)?
        {
            let files = local_files(&list, header);
            if !files.is_empty() {
                return Ok(ClipboardContent::Files(files));
            }
        }
    }
    if offered(PNG)
        && let Some(png) = fetch(wire, PNG, budget)?
        && png.starts_with(PNG_SIGNATURE)
    {
        return Ok(ClipboardContent::Image(png));
    }
    let text_budget = &mut (*budget).min(MAX_TEXT);
    for target in UTF8_TEXT {
        if offered(target)
            && let Some(text) = fetch(wire, target, text_budget)?
        {
            return Ok(ClipboardContent::Text(
                String::from_utf8_lossy(&text).into_owned(),
            ));
        }
    }
    if offered(LATIN1_TEXT)
        && let Some(text) = fetch(wire, LATIN1_TEXT, text_budget)?
    {
        return Ok(ClipboardContent::Text(
            text.iter().map(|&byte| char::from(byte)).collect(),
        ));
    }
    bail!(i18n::t().os.clipboard_empty)
}

/// The clipboard as `target`, or none when it is refused. What is read
/// comes off `budget`.
fn fetch(wire: &mut impl Wire, target: &str, budget: &mut usize) -> Result<Option<Vec<u8>>> {
    wire.request(target)?;
    loop {
        match wire.next_event()? {
            Wait::Converted(false) => return Ok(None),
            Wait::Converted(true) => break,
            Wait::NewValue | Wait::Other => {}
        }
    }
    let (kind, bytes) = take(wire, budget)?;
    match kind {
        Kind::Missing => Ok(None),
        Kind::Data => Ok(Some(bytes)),
        Kind::Incremental => incremental(wire, budget).map(Some),
    }
}

/// The whole property, then deleted: for an incremental transfer the
/// deletion asks for the next piece. What is read comes off `budget`.
fn take(wire: &mut impl Wire, budget: &mut usize) -> Result<(Kind, Vec<u8>)> {
    let mut bytes = Vec::new();
    let kind = loop {
        let offset = u32::try_from(bytes.len()).context(i18n::t().os.clipboard_too_large)?;
        let page = wire.page(offset)?;
        *budget = budget
            .checked_sub(page.bytes.len())
            .context(i18n::t().os.clipboard_too_large)?;
        bytes.extend_from_slice(&page.bytes);
        // A page that ends early would make the next offset wrong.
        if page.after == 0 || page.bytes.is_empty() || page.bytes.len() % 4 != 0 {
            break page.kind;
        }
    };
    wire.delete()?;
    Ok((kind, bytes))
}

fn incremental(wire: &mut impl Wire, budget: &mut usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        if wire.next_event()? != Wait::NewValue {
            continue;
        }
        let (kind, piece) = take(wire, budget)?;
        match kind {
            // Left from before the transfer began, or deleted meanwhile.
            Kind::Missing | Kind::Incremental => {}
            Kind::Data if piece.is_empty() => return Ok(data),
            Kind::Data => data.extend_from_slice(&piece),
        }
    }
}

/// The local files of a list of URIs, one per line. GNOME's own list starts
/// with a line that says whether they were copied or cut.
fn local_files(list: &[u8], header: bool) -> Vec<PathBuf> {
    list.split(|&byte| byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .skip(usize::from(header))
        .filter(|line| !line.is_empty() && !line.starts_with(b"#"))
        .filter_map(file_path)
        .collect()
}
/// The path of a `file://` URI on this computer.
fn file_path(uri: &[u8]) -> Option<PathBuf> {
    let rest = uri.strip_prefix(b"file://")?;
    let rest = rest.strip_prefix(b"localhost").unwrap_or(rest);
    // Anything else before the path names another computer.
    if !rest.starts_with(b"/") {
        return None;
    }
    let path = percent_decoded(rest)?;
    (!path.contains(&0)).then(|| PathBuf::from(OsString::from_vec(path)))
}
fn percent_decoded(text: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((&byte, tail)) = rest.split_first() {
        if byte == b'%' {
            let hex = tail.get(..2)?;
            let hex = std::str::from_utf8(hex).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(byte);
            rest = tail;
        }
    }
    Some(bytes)
}

/// A connection to the X server named by `DISPLAY`, with a hidden window
/// whose property receives the clipboard.
struct X11 {
    conn: RustConnection,
    window: u32,
    atoms: HashMap<&'static str, u32>,
    clipboard: u32,
    property: u32,
    incremental: u32,
    deadlines: Deadlines,
}
/// When a read of the clipboard is given up.
struct Deadlines {
    started: Instant,
    /// When the program that holds it last did something for this read.
    heard: Instant,
}
impl Deadlines {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            heard: now,
        }
    }
    fn heard(&mut self, now: Instant) {
        self.heard = now;
    }
    fn check(&self, now: Instant) -> Result<()> {
        if now.saturating_duration_since(self.heard) > QUIET
            || now.saturating_duration_since(self.started) > TOTAL
        {
            bail!(i18n::t().os.clipboard_timeout);
        }
        Ok(())
    }
}
impl X11 {
    fn connect() -> Result<Self> {
        if std::env::var_os("DISPLAY").is_none_or(|display| display.is_empty()) {
            bail!(i18n::t().os.clipboard_no_display);
        }
        let (conn, screen) = x11rb::connect(None).context(i18n::t().os.clipboard_no_display)?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .context(i18n::t().os.clipboard_no_display)?
            .root;
        let window = conn.generate_id()?;
        conn.create_window(
            0,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        let intern = |name: &str| -> Result<u32> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        let (clipboard, property, incremental) = (
            intern("CLIPBOARD")?,
            intern("ASSH_CLIPBOARD")?,
            intern("INCR")?,
        );
        let mut atoms = HashMap::new();
        for name in KNOWN.into_iter().chain(["TARGETS"]) {
            atoms.insert(name, intern(name)?);
        }
        Ok(Self {
            conn,
            window,
            atoms,
            clipboard,
            property,
            incremental,
            deadlines: Deadlines::new(Instant::now()),
        })
    }
}
impl Wire for X11 {
    fn request(&mut self, target: &str) -> Result<()> {
        let target = *self
            .atoms
            .get(target)
            .context(i18n::t().os.clipboard_empty)?;
        self.conn.delete_property(self.window, self.property)?;
        self.conn.convert_selection(
            self.window,
            self.clipboard,
            target,
            self.property,
            x11rb::CURRENT_TIME,
        )?;
        self.conn.flush()?;
        self.deadlines.heard(Instant::now());
        Ok(())
    }
    fn next_event(&mut self) -> Result<Wait> {
        loop {
            // Checked before every event too: a stream of unrelated ones
            // must not keep the read going.
            self.deadlines.check(Instant::now())?;
            if let Some(event) = self.conn.poll_for_event()? {
                let wait = match event {
                    Event::SelectionNotify(notify) if notify.requestor == self.window => {
                        Wait::Converted(notify.property != x11rb::NONE)
                    }
                    Event::PropertyNotify(change)
                        if change.window == self.window
                            && change.atom == self.property
                            && change.state == Property::NEW_VALUE =>
                    {
                        Wait::NewValue
                    }
                    _ => Wait::Other,
                };
                if wait != Wait::Other {
                    self.deadlines.heard(Instant::now());
                }
                return Ok(wait);
            }
            // Off the runtime: this whole read runs in `spawn_blocking`.
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn page(&mut self, offset: u32) -> Result<Page> {
        self.deadlines.check(Instant::now())?;
        let reply = self
            .conn
            .get_property(
                false,
                self.window,
                self.property,
                AtomEnum::ANY,
                offset / 4,
                PAGE_BYTES / 4,
            )?
            .reply()?;
        let kind = if reply.type_ == x11rb::NONE {
            Kind::Missing
        } else if reply.type_ == self.incremental {
            Kind::Incremental
        } else {
            Kind::Data
        };
        Ok(Page {
            kind,
            bytes: reply.value,
            after: reply.bytes_after,
        })
    }
    fn delete(&mut self) -> Result<()> {
        self.conn.delete_property(self.window, self.property)?;
        self.conn.flush()?;
        Ok(())
    }
    fn known_targets(&mut self, list: &[u8]) -> Result<Vec<&'static str>> {
        let offered = list
            .as_chunks::<4>()
            .0
            .iter()
            .map(|atom| u32::from_ne_bytes(*atom))
            .collect::<Vec<_>>();
        Ok(KNOWN
            .into_iter()
            .filter(|name| {
                self.atoms
                    .get(name)
                    .is_some_and(|atom| offered.contains(atom))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A clipboard program that answers each target from a script: the
    /// pages of the property after the conversion, then, for an
    /// incremental transfer, one piece for each deletion.
    #[derive(Default)]
    struct Fake {
        answers: HashMap<&'static str, Answer>,
        /// What the property holds now: its kind and bytes.
        property: Option<(Kind, Vec<u8>)>,
        pieces: VecDeque<Vec<u8>>,
        events: VecDeque<Wait>,
        requested: Vec<String>,
        /// Events the program sends before it goes silent.
        silent_after: Option<usize>,
    }
    enum Answer {
        Refused,
        Whole(Vec<u8>),
        Pieces(Vec<Vec<u8>>),
    }
    impl Wire for Fake {
        fn request(&mut self, target: &str) -> Result<()> {
            self.requested.push(target.to_owned());
            self.property = None;
            self.pieces.clear();
            let answer = self.answers.get(target);
            match answer {
                None | Some(Answer::Refused) => self.events.push_back(Wait::Converted(false)),
                Some(Answer::Whole(bytes)) => {
                    self.property = Some((Kind::Data, bytes.clone()));
                    self.events.push_back(Wait::Converted(true));
                }
                Some(Answer::Pieces(pieces)) => {
                    // The empty piece at the end says it is complete.
                    self.pieces = pieces.iter().cloned().chain([vec![]]).collect();
                    // The value it began with, still announced.
                    self.events.push_back(Wait::NewValue);
                    self.property = Some((Kind::Incremental, vec![]));
                    self.events.push_back(Wait::Other);
                    self.events.push_back(Wait::Converted(true));
                }
            }
            Ok(())
        }
        fn next_event(&mut self) -> Result<Wait> {
            if let Some(left) = &mut self.silent_after {
                if *left == 0 {
                    bail!(i18n::t().os.clipboard_timeout);
                }
                *left -= 1;
            }
            self.events
                .pop_front()
                .context(i18n::t().os.clipboard_timeout)
        }
        fn page(&mut self, offset: u32) -> Result<Page> {
            let Some((kind, bytes)) = &self.property else {
                return Ok(Page {
                    kind: Kind::Missing,
                    bytes: vec![],
                    after: 0,
                });
            };
            let start = (offset as usize).min(bytes.len());
            let end = (start + PAGE_BYTES as usize).min(bytes.len());
            Ok(Page {
                kind: *kind,
                bytes: bytes[start..end].to_vec(),
                after: (bytes.len() - end) as u32,
            })
        }
        fn delete(&mut self) -> Result<()> {
            // Emptied, the property gets the next piece, if one is due.
            self.property = self.pieces.pop_front().map(|piece| {
                self.events.push_back(Wait::NewValue);
                (Kind::Data, piece)
            });
            Ok(())
        }
        fn known_targets(&mut self, list: &[u8]) -> Result<Vec<&'static str>> {
            let names = String::from_utf8_lossy(list);
            Ok(KNOWN
                .into_iter()
                .filter(|name| names.split(',').any(|offered| offered == *name))
                .collect())
        }
    }
    fn fake(answers: Vec<(&'static str, Answer)>) -> Fake {
        let targets = answers
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(",");
        let mut answers = answers.into_iter().collect::<HashMap<_, _>>();
        answers.insert("TARGETS", Answer::Whole(targets.into_bytes()));
        Fake {
            answers,
            ..Fake::default()
        }
    }
    fn png(size: usize) -> Vec<u8> {
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.extend((0..size).map(|i| (i % 251) as u8));
        bytes
    }

    #[test]
    fn local_files_are_read_from_a_uri_list() {
        let list = b"# copied by a file manager\r\nfile:///home/ana/Relat%C3%B3rio%20final.pdf\r\nfile://localhost/tmp/a%25b\r\nfile://server/share/x\r\nhttps://example.com/y\r\nfile:///bad%2\r\nfile:///nul%00\r\n\r\n";
        assert_eq!(
            local_files(list, false),
            [
                PathBuf::from("/home/ana/Relatório final.pdf"),
                PathBuf::from("/tmp/a%b")
            ]
        );
        assert_eq!(
            local_files(b"copy\nfile:///tmp/one\nfile:///tmp/two", true),
            [PathBuf::from("/tmp/one"), PathBuf::from("/tmp/two")]
        );
        // A name that is not UTF-8 is kept byte for byte.
        assert_eq!(
            local_files(b"file:///tmp/caf%E9", false),
            [PathBuf::from(OsString::from_vec(b"/tmp/caf\xe9".to_vec()))]
        );
    }

    #[test]
    fn files_come_before_an_image_and_an_image_before_text() {
        let mut board = fake(vec![
            (UTF8_TEXT[0], Answer::Whole(b"file:///tmp/a".to_vec())),
            (PNG, Answer::Whole(png(10))),
            (URI_LIST, Answer::Whole(b"file:///tmp/a%20b".to_vec())),
        ]);
        assert_eq!(
            choose(&mut board).unwrap(),
            ClipboardContent::Files(vec![PathBuf::from("/tmp/a b")])
        );
        // Only remote URIs: not files, so the image is next.
        let mut board = fake(vec![
            (URI_LIST, Answer::Whole(b"https://example.com/x".to_vec())),
            (PNG, Answer::Whole(png(10))),
            (UTF8_TEXT[0], Answer::Whole(b"hi".to_vec())),
        ]);
        assert_eq!(
            choose(&mut board).unwrap(),
            ClipboardContent::Image(png(10))
        );
        // Not a PNG after all, and a refused target: text is next.
        let mut board = fake(vec![
            (GNOME_FILES, Answer::Refused),
            (PNG, Answer::Whole(b"GIF89a".to_vec())),
            (UTF8_TEXT[1], Answer::Whole("olá".as_bytes().to_vec())),
        ]);
        assert_eq!(
            choose(&mut board).unwrap(),
            ClipboardContent::Text("olá".into())
        );
        for target in &UTF8_TEXT[2..] {
            let mut board = fake(vec![(*target, Answer::Whole(b"plain".to_vec()))]);
            assert_eq!(
                choose(&mut board).unwrap(),
                ClipboardContent::Text("plain".into()),
                "{target}"
            );
        }
        let mut board = fake(vec![(LATIN1_TEXT, Answer::Whole(b"caf\xe9".to_vec()))]);
        assert_eq!(
            choose(&mut board).unwrap(),
            ClipboardContent::Text("café".into())
        );
        let mut board = fake(vec![]);
        assert_eq!(
            choose(&mut board).unwrap_err().to_string(),
            i18n::t().os.clipboard_empty
        );
        // Nobody holds the clipboard: not even its targets.
        let mut board = Fake::default();
        assert!(choose(&mut board).is_err());
        assert_eq!(board.requested, ["TARGETS"]);
    }

    #[test]
    fn a_large_value_is_read_page_by_page() {
        let image = png(3 * PAGE_BYTES as usize + 17);
        let mut board = fake(vec![(PNG, Answer::Whole(image.clone()))]);
        assert_eq!(choose(&mut board).unwrap(), ClipboardContent::Image(image));
    }

    #[test]
    fn an_incremental_transfer_is_joined_in_order_once() {
        let image = png(5000);
        let pieces = image.chunks(1000).map(<[u8]>::to_vec).collect();
        let mut board = fake(vec![(PNG, Answer::Pieces(pieces))]);
        assert_eq!(choose(&mut board).unwrap(), ClipboardContent::Image(image));
    }

    #[test]
    fn a_read_ends_when_the_holder_is_silent_or_takes_too_long() {
        let start = Instant::now();
        let mut deadlines = Deadlines::new(start);
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
        assert!(deadlines.check(at(2.9)).is_ok());
        assert!(deadlines.check(at(3.1)).is_err());
        // Each answer gives it more time, but never more than the total.
        for second in (2..TOTAL.as_secs()).step_by(2) {
            deadlines.heard(at(second as f64));
            assert!(deadlines.check(at(second as f64 + 1.0)).is_ok(), "{second}");
        }
        assert!(deadlines.check(at(TOTAL.as_secs_f64() + 0.1)).is_err());
    }

    #[test]
    fn the_size_limit_counts_every_target_tried() {
        // Each target fits in the budget, but not all three together.
        let mut board = fake(vec![
            (URI_LIST, Answer::Whole(vec![b'x'; 60])),
            (PNG, Answer::Whole(vec![b'y'; 60])),
            (UTF8_TEXT[3], Answer::Whole(vec![b'z'; 60])),
        ]);
        assert_eq!(
            choose_within(&mut board, 170).unwrap_err().to_string(),
            i18n::t().os.clipboard_too_large
        );
        // Text has a smaller limit of its own.
        let mut board = fake(vec![(
            UTF8_TEXT[0],
            Answer::Whole(vec![b'a'; MAX_TEXT + 1]),
        )]);
        assert_eq!(
            choose(&mut board).unwrap_err().to_string(),
            i18n::t().os.clipboard_too_large
        );
    }

    #[test]
    fn a_silent_or_oversized_clipboard_is_given_up() {
        let pieces = vec![png(100), vec![1; 100], vec![2; 100]];
        let mut board = fake(vec![(PNG, Answer::Pieces(pieces))]);
        board.silent_after = Some(6);
        assert_eq!(
            choose(&mut board).unwrap_err().to_string(),
            i18n::t().os.clipboard_timeout
        );
        let mut board = fake(vec![(PNG, Answer::Whole(png(100)))]);
        board.request(PNG).unwrap();
        assert_eq!(board.next_event().unwrap(), Wait::Converted(true));
        assert_eq!(
            take(&mut board, &mut 50).unwrap_err().to_string(),
            i18n::t().os.clipboard_too_large
        );
    }
}
