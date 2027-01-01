//! A string value (02, L4): bytes, read as UTF-8 by the character
//! operations (`fung_front::text`). Whether the bytes are valid UTF-8 is
//! known from when the string is made, so the checks of the operations
//! that need text cost nothing more. The number of characters is counted
//! the first time `len` asks; `s[i]` reads only up to `i`.
//!
//! A slice of valid UTF-8 is a view of the bytes of the string it was cut
//! from, made in O(1) (VA69): the slices of a loop that eats a string from
//! either end copy nothing. A piece much smaller than the bytes it would
//! keep alive is copied instead (`Text::slice`), so a small piece of a
//! big text lets the big text go. A string that is not UTF-8 remembers
//! where its first and last bytes outside UTF-8 are: a piece that holds
//! one is a view too (VA72), and one before the first or after the last
//! is copied once into text of its own, whose slices are views again.
//!
//! `x + piece` on a long `x` that another value holds copies nothing
//! either (D192, `Text::join`): the piece goes on a tail that the texts
//! grown one from another share, and each of them is the front and the
//! tail up to its own length. The bytes are laid out by the first read
//! (`as_bytes`), once, and into the front itself when nothing else holds
//! it. So a text kept in a map, a list or an atom and added to in a loop
//! costs what the pieces cost, as one held by a single variable does.

use std::borrow::Borrow;
use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::rc::Rc;

use fung_front::text;

/// Valid UTF-8 is kept as a `String`, so the text is at hand without
/// another check and `str`'s own fast paths serve it; other bytes as
/// they are.
#[derive(Clone)]
enum Repr {
    Utf8(String),
    Bytes(Box<Raw>),
    /// Valid text and the bytes after it that begin a character and do
    /// not end it: what a text held alone is while a character is put
    /// after it in pieces (VA88).
    Open(Box<Open>),
    /// Bytes `lo..hi` of `root`, at character boundaries. `root` is never
    /// a view itself (VA69). A view of a root that is not UTF-8 holds one
    /// of its bytes outside UTF-8, so it is not UTF-8 either (VA72).
    View {
        root: Rc<Text>,
        lo: usize,
        hi: usize,
    },
    /// A text and the pieces put after it, not copied together yet.
    Joined(Joined),
}

/// Bytes that are not valid UTF-8.
#[derive(Clone)]
struct Raw {
    bytes: Vec<u8>,
    /// Where the bytes stop being valid UTF-8: known from when they were
    /// checked, and never moved by what is put after them.
    first: usize,
    /// Whether all that is wrong is that the bytes end in the middle of
    /// a character (`first` is where it begins): bytes put after them
    /// may make them text. Otherwise nothing put after them does.
    open: bool,
    /// The offset of a byte outside UTF-8 as near the end as is known,
    /// found the first time a big piece is cut after `first` (VA72);
    /// `UNKNOWN` before.
    last: Cell<usize>,
}

const UNKNOWN: usize = usize::MAX;

impl Raw {
    /// `bytes`, which stop being UTF-8 as `e` says.
    fn new(bytes: Vec<u8>, e: std::str::Utf8Error) -> Raw {
        Raw {
            bytes,
            first: e.valid_up_to(),
            open: e.error_len().is_none(),
            last: Cell::new(UNKNOWN),
        }
    }

    /// The offset of the last byte outside UTF-8.
    fn last(&self) -> usize {
        if self.last.get() == UNKNOWN {
            let last = last_bad(&self.bytes[self.first..]).expect("not UTF-8");
            self.last.set(self.first + last);
        }
        self.last.get()
    }
}

/// The offset of the last byte of `b` outside UTF-8. `b` starts where a
/// character does.
fn last_bad(b: &[u8]) -> Option<usize> {
    let (mut at, mut last) = (0, None);
    for chunk in b.utf8_chunks() {
        at += chunk.valid().len() + chunk.invalid().len();
        if !chunk.invalid().is_empty() {
            last = Some(at - 1);
        }
    }
    last
}

/// See `Repr::Open`.
#[derive(Clone)]
struct Open {
    text: String,
    /// The first `n` (one to three) are the bytes after the text.
    tail: [u8; 3],
    n: u8,
    /// The text and the bytes after it as one run of bytes, made by the
    /// first read.
    flat: OnceCell<Box<[u8]>>,
}

impl Open {
    fn new(text: String, after: &[u8]) -> Open {
        let mut tail = [0; 3];
        tail[..after.len()].copy_from_slice(after);
        Open {
            text,
            tail,
            n: after.len() as u8,
            flat: OnceCell::new(),
        }
    }

    fn tail(&self) -> &[u8] {
        &self.tail[..usize::from(self.n)]
    }

    fn len(&self) -> usize {
        self.text.len() + usize::from(self.n)
    }

    fn bytes(&self) -> &[u8] {
        self.flat
            .get_or_init(|| [self.text.as_bytes(), self.tail()].concat().into())
    }
}

/// `rest` put after `text`: text while `rest` is, text that ends in the
/// middle of a character, or bytes.
fn put_after(mut text: String, rest: &[u8]) -> Repr {
    match std::str::from_utf8(rest) {
        Ok(s) => {
            text.push_str(s);
            Repr::Utf8(text)
        }
        Err(e) if e.error_len().is_none() => {
            let (valid, after) = rest.split_at(e.valid_up_to());
            text.push_str(std::str::from_utf8(valid).expect("valid up to the error"));
            Repr::Open(Box::new(Open::new(text, after)))
        }
        Err(e) => {
            let first = text.len() + e.valid_up_to();
            let mut bytes = text.into_bytes();
            bytes.extend_from_slice(rest);
            Repr::Bytes(Box::new(Raw {
                bytes,
                first,
                open: false,
                last: Cell::new(UNKNOWN),
            }))
        }
    }
}

/// A character boundary of `b` at most three characters before its end,
/// and how many characters that is. Bytes put after `b` change none of
/// its characters before it: only the bytes that begin a character at
/// the very end, three at most, can become part of one.
fn seam(b: &[u8]) -> (usize, usize) {
    let (mut at, mut n) = (b.len(), 0);
    while n < 3 && at > 0 {
        // `last` reads four bytes at most
        let near = &b[at.saturating_sub(4)..at];
        at -= text::last(near).map_or(1, text::Unit::byte_len);
        n += 1;
    }
    (at, n)
}

/// How the bytes of a text end, which is what bytes put after them
/// need to know: valid text; valid text and then one to three bytes that
/// begin a character and do not end it; or bytes that nothing put after
/// them makes UTF-8.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Text,
    Open(u8),
    Bytes,
}

impl End {
    fn of(b: &[u8]) -> End {
        match std::str::from_utf8(b) {
            Ok(_) => End::Text,
            Err(e) if e.error_len().is_none() => End::Open((b.len() - e.valid_up_to()) as u8),
            Err(_) => End::Bytes,
        }
    }

    /// How `end`, whose last bytes are `last`, ends once `y` is put
    /// after it.
    fn then(self, last: &[u8], y: &Text) -> End {
        match self {
            End::Bytes => End::Bytes,
            End::Text => y.end(),
            End::Open(_) if y.byte_len() == 0 => self,
            End::Open(n) => {
                let mut rest = last[last.len() - usize::from(n)..].to_vec();
                y.write(&mut rest);
                End::of(&rest)
            }
        }
    }
}

/// How many of the last bytes of a text bytes put after it may change
/// the reading of: three characters (`seam`), of four bytes at most.
const NEAR: usize = 12;

/// The characters of a text of `n` characters that ends as `end` does,
/// in the bytes `last` (`NEAR` of them, or all), once `y` is put after
/// it. Valid text changes nothing before it, and nothing changes after
/// valid text; otherwise the characters where the two meet are counted
/// again.
fn count_with(n: usize, end: End, last: &[u8], y: &Text) -> usize {
    if end == End::Text || y.is_utf8() {
        return n + y.char_len();
    }
    let (from, back) = seam(last);
    let mut near = last[from..].to_vec();
    y.write(&mut near);
    n - back + text::char_count(&near)
}

/// A text that ends in a shared tail (D192). Before its first read it is
/// the first `len` bytes of `tail`; after it, the text `flat`, and the
/// tail is let go.
struct Joined {
    tail: Cell<Option<Rc<Tail>>>,
    len: usize,
    flat: OnceCell<Rc<Text>>,
}

/// What the texts grown one from another share: the text they all start
/// with and every piece put after it, in order. A text is a length of
/// this, so a piece is only pushed by the text that ends where the tail
/// ends now (`push`). The bytes are only read under a borrow that never
/// leaves this module.
///
/// A tail ends once it holds twice the bytes it began with: the text at
/// its end is laid out and the next piece starts a new tail after it. So
/// a text kept and never read keeps at most about twice its own bytes
/// alive, whatever was put after it, and what that costs (the bytes
/// moved to the front) doubles each time: linear in all.
struct Tail(RefCell<Pieces>);

/// What `Tail::push` did.
enum Pushed {
    /// How the text with the piece ends, and its characters when the
    /// text before was counted.
    Yes(End, Option<usize>),
    /// The tail has grown past the text already: another text was grown
    /// from it.
    Forked,
    /// The tail holds twice what it began with.
    Full,
}

/// The pieces of a tail: text while every one of them was valid UTF-8,
/// read without a check; bytes from the first that was not.
enum More {
    Text(String),
    Bytes(Vec<u8>),
}

impl More {
    fn bytes(&self) -> &[u8] {
        match self {
            More::Text(s) => s.as_bytes(),
            More::Bytes(b) => b,
        }
    }

    fn push(&mut self, y: &Text) {
        match (&mut *self, y.as_str()) {
            (More::Text(s), Some(piece)) => s.push_str(piece),
            (More::Text(s), None) => {
                let mut b = std::mem::take(s).into_bytes();
                y.write(&mut b);
                *self = More::Bytes(b);
            }
            (More::Bytes(b), _) => y.write(b),
        }
    }

    fn cut_front(&mut self, n: usize) {
        match self {
            More::Text(s) => drop(s.drain(..n)),
            More::Bytes(b) => drop(b.drain(..n)),
        }
    }

    #[cfg(test)]
    fn capacity(&self) -> usize {
        match self {
            More::Text(s) => s.capacity(),
            More::Bytes(b) => b.capacity(),
        }
    }
}

struct Pieces {
    /// Never `Joined`. Laying a text out moves its bytes here
    /// (`Tail::lay_out`), so the next text laid out adds only what came
    /// after: a loop that reads the text of each step stays linear.
    front: Rc<Text>,
    /// The pieces after the front, from byte `done` on: the bytes before
    /// it are in the front already, and are cut off once they are half
    /// of the buffer.
    more: More,
    done: usize,
    /// The bytes of the front when the tail was made.
    born: usize,
    /// How the front and the pieces end.
    end: End,
}

impl Pieces {
    /// The bytes of the front and the pieces.
    fn len(&self) -> usize {
        self.front.byte_len() + self.more.bytes().len() - self.done
    }

    /// The last `NEAR` bytes of the front and the pieces, or all.
    fn last(&self) -> Vec<u8> {
        let more = &self.more.bytes()[self.done..];
        let mut last = self.front.last_bytes(NEAR.saturating_sub(more.len()));
        last.extend_from_slice(&more[more.len().saturating_sub(NEAR)..]);
        last
    }

    /// Puts `y` after the pieces: how the text ends then, and its
    /// characters when the text before had `counted`.
    fn put(&mut self, y: &Text, counted: Option<usize>) -> (End, Option<usize>) {
        // text after text: nothing to look at
        let last = match self.end {
            End::Text => Vec::new(),
            _ => self.last(),
        };
        let chars = counted.map(|n| count_with(n, self.end, &last, y));
        self.end = self.end.then(&last, y);
        self.more.push(y);
        (self.end, chars)
    }

    /// Moves the next `n` bytes of the pieces into the front: into the
    /// front's own buffer when nothing else holds it, a copy otherwise.
    fn settle(&mut self, n: usize) {
        let piece = &self.more.bytes()[self.done..self.done + n];
        match (&self.more, self.front.is_utf8()) {
            (More::Text(s), true) => {
                let piece = &s[self.done..self.done + n];
                let in_place = Rc::get_mut(&mut self.front).is_some_and(|t| t.grow(piece));
                if in_place {
                    // what was known of the shorter text
                    self.front.ascii.set(ASCII_UNKNOWN);
                    self.front.chars.set(UNCOUNTED);
                } else {
                    let mut s = String::with_capacity(self.front.byte_len() + n);
                    s.push_str(self.front.as_str().expect("the front is UTF-8"));
                    s.push_str(piece);
                    self.front = Rc::new(Text::with(Repr::Utf8(s), ASCII_UNKNOWN));
                }
            }
            _ => {
                let piece = Text::new(piece.to_vec());
                let in_place = Rc::get_mut(&mut self.front).is_some_and(|t| t.append(&piece));
                if !in_place {
                    self.front = Rc::new(Text::concat(&self.front, &piece));
                }
            }
        }
        self.done += n;
        if self.done * 2 >= self.more.bytes().len() {
            self.more.cut_front(self.done);
            self.done = 0;
        }
    }
}

impl Tail {
    /// A tail of `y` after `front`, with how the two end and their
    /// characters when `front` is counted.
    fn after(front: Rc<Text>, y: &Text) -> (Rc<Tail>, End, Option<usize>) {
        let (born, counted) = (front.byte_len(), front.counted());
        let mut pieces = Pieces {
            end: front.end(),
            front,
            more: More::Text(String::new()),
            done: 0,
            born,
        };
        let (end, chars) = pieces.put(y, counted);
        (Rc::new(Tail(RefCell::new(pieces))), end, chars)
    }

    /// Puts `y` after a text of `len` bytes, when that text is the end
    /// of the tail and the tail is not full.
    fn push(&self, len: usize, y: &Text, counted: Option<usize>) -> Pushed {
        let mut pieces = self.0.borrow_mut();
        if pieces.len() != len {
            return Pushed::Forked;
        }
        if len >= 2 * pieces.born {
            return Pushed::Full;
        }
        let (end, chars) = pieces.put(y, counted);
        Pushed::Yes(end, chars)
    }

    /// The first `len` bytes as one text. They become the front, which
    /// the texts still on the tail go on from; a text shorter than the
    /// front (an older one, read late) is a piece of it.
    fn lay_out(this: Rc<Tail>, len: usize) -> Rc<Text> {
        let mut pieces = this.0.borrow_mut();
        let front = pieces.front.byte_len();
        if len < front {
            return Text::piece(&pieces.front, 0, len, None);
        }
        if len > front {
            pieces.settle(len - front);
        }
        let flat = pieces.front.clone();
        drop(pieces);
        // The last text of the tail takes the front with it: nothing else
        // holds it then, so it grows in place when it is added to.
        drop(this);
        flat
    }
}

impl Joined {
    fn tail(&self) -> Option<Rc<Tail>> {
        let tail = self.tail.take();
        self.tail.set(tail.clone());
        tail
    }
}

/// A copy shares the tail, or the text laid out.
impl Clone for Joined {
    fn clone(&self) -> Joined {
        Joined {
            tail: Cell::new(self.tail()),
            len: self.len,
            flat: self.flat.clone(),
        }
    }
}

/// What is known of whether a string is ASCII: a view of a non-ASCII text
/// may be ASCII, and is not looked at to say so until a caller needs to
/// know (`Text::is_ascii`).
const ASCII: u8 = 0;
const NOT_ASCII: u8 = 1;
const ASCII_UNKNOWN: u8 = 2;

#[derive(Clone)]
pub struct Text {
    repr: Repr,
    ascii: Cell<u8>,
    /// Of a joined text: whether its bytes are valid UTF-8, known from
    /// how the text it was grown from ended (`End`). Not read for any
    /// other.
    whole: Cell<bool>,
    /// The number of characters once counted (`UNCOUNTED` before): a
    /// string is never changed, so `len` counts it once (VA12).
    chars: Cell<usize>,
    /// Where characters were found, kept once a lookup is not near the
    /// start (`Seek`): boxed, so a string that is never looked into that
    /// way, ASCII or short, carries one word for it.
    seek: OnceCell<Box<Seek>>,
}

/// What a non-ASCII string remembers of its lookups by character number.
#[derive(Clone, Default)]
struct Seek {
    /// The last character found by its number, and its byte offset: a
    /// loop of `s[i]` reads on from there instead of from the start each
    /// time (VA35).
    cursor: Cell<(usize, usize)>,
    /// The byte offset of every `STRIDE`th character, made the first time
    /// a character is looked up far behind the cursor (VA68): any lookup
    /// after that reads fewer than `STRIDE` characters.
    marks: OnceCell<Box<[usize]>>,
}

const UNCOUNTED: usize = usize::MAX;

/// A text another value holds is joined (`Text::join`) from this many
/// bytes; a shorter one is copied, which costs less than the tail.
const JOIN_MIN: usize = 4096;

/// Characters between two marks; also how far a lookup walks from the
/// cursor, the start or the end before the marks are worth having.
const STRIDE: usize = 64;

/// A piece of at most this many bytes is copied, never a view: it costs
/// no more than the view and holds nothing else alive.
const SMALL_PIECE: usize = 64;

/// A piece is a view only while it is at least this fraction (1/KEEP) of
/// the bytes it would keep alive; a smaller one is copied. Eating a text
/// from one end then copies a quarter, a sixteenth … of it: O(n) in all.
const KEEP: usize = 4;

impl Text {
    fn with(repr: Repr, ascii: u8) -> Text {
        Text {
            repr,
            ascii: Cell::new(ascii),
            whole: Cell::new(true),
            chars: Cell::new(UNCOUNTED),
            seek: OnceCell::new(),
        }
    }

    pub fn new(bytes: Vec<u8>) -> Text {
        match String::from_utf8(bytes) {
            Ok(s) => Text::from(s),
            Err(e) => {
                let error = e.utf8_error();
                let raw = Raw::new(e.into_bytes(), error);
                Text::with(Repr::Bytes(Box::new(raw)), NOT_ASCII)
            }
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        match &self.repr {
            Repr::Utf8(s) => s.as_bytes(),
            Repr::Bytes(raw) => &raw.bytes,
            Repr::Open(open) => open.bytes(),
            Repr::View { root, lo, hi } => &root.as_bytes()[*lo..*hi],
            Repr::Joined(j) => self.laid_out(j).as_bytes(),
        }
    }

    /// The number of bytes, without laying a joined text out.
    pub fn byte_len(&self) -> usize {
        match &self.repr {
            Repr::Utf8(s) => s.len(),
            Repr::Bytes(raw) => raw.bytes.len(),
            Repr::Open(open) => open.len(),
            Repr::View { lo, hi, .. } => hi - lo,
            Repr::Joined(j) => j.len,
        }
    }

    /// The bytes of a joined text as one text, made by the first call
    /// (D192). It learns what this text knows of its characters.
    fn laid_out<'a>(&self, j: &'a Joined) -> &'a Rc<Text> {
        j.flat.get_or_init(|| {
            let tail = j.tail.take().expect("a text not laid out has its tail");
            let flat = Tail::lay_out(tail, j.len);
            if self.ascii.get() != ASCII_UNKNOWN {
                flat.ascii.set(self.ascii.get());
            }
            if self.chars.get() != UNCOUNTED {
                flat.chars.set(self.chars.get());
            }
            flat
        })
    }

    pub fn into_bytes(self) -> Vec<u8> {
        if let Repr::Joined(j) = &self.repr {
            let flat = self.laid_out(j).clone();
            drop(self);
            return Rc::unwrap_or_clone(flat).into_bytes();
        }
        match self.repr {
            Repr::Utf8(s) => s.into_bytes(),
            Repr::Bytes(raw) => raw.bytes,
            Repr::Open(open) => {
                let mut b = open.text.into_bytes();
                b.extend_from_slice(&open.tail[..usize::from(open.n)]);
                b
            }
            Repr::View { root, lo, hi } => root.as_bytes()[lo..hi].to_vec(),
            Repr::Joined(_) => unreachable!("laid out above"),
        }
    }

    /// The text, when it is valid UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        match &self.repr {
            Repr::Utf8(s) => Some(s),
            Repr::Bytes(_) | Repr::Open(_) => None,
            Repr::View { root, lo, hi } => root.as_str().map(|s| &s[*lo..*hi]),
            Repr::Joined(j) => self.laid_out(j).as_str(),
        }
    }

    /// Whether every byte is ASCII. A view not yet known to be is looked
    /// at once.
    pub fn is_ascii(&self) -> bool {
        match self.ascii.get() {
            ASCII => true,
            NOT_ASCII => false,
            _ => {
                let a = self.as_bytes().is_ascii();
                self.ascii.set(if a { ASCII } else { NOT_ASCII });
                a
            }
        }
    }

    /// Whether the string is known to be ASCII without looking at it: the
    /// fast paths of the lookups, which are only slower when it is not
    /// known.
    fn known_ascii(&self) -> bool {
        self.ascii.get() == ASCII
    }

    pub fn is_utf8(&self) -> bool {
        match &self.repr {
            Repr::Utf8(_) => true,
            Repr::Bytes(_) | Repr::Open(_) => false,
            Repr::View { root, .. } => root.is_utf8(),
            Repr::Joined(_) => self.whole.get(),
        }
    }

    /// How the bytes end (`End`). Bytes whose text is not at hand are
    /// looked at: a view of bytes that are not UTF-8.
    fn end(&self) -> End {
        match &self.repr {
            Repr::Utf8(_) => End::Text,
            Repr::Open(open) => End::Open(open.n),
            Repr::Bytes(raw) if raw.open => End::Open((raw.bytes.len() - raw.first) as u8),
            Repr::Bytes(_) => End::Bytes,
            Repr::View { .. } | Repr::Joined(_) if self.is_utf8() => End::Text,
            Repr::View { .. } | Repr::Joined(_) => End::of(self.as_bytes()),
        }
    }

    /// The last `n` bytes, or all, without laying out a text that ends
    /// in the middle of a character.
    fn last_bytes(&self, n: usize) -> Vec<u8> {
        match &self.repr {
            Repr::Open(open) => {
                let (text, tail) = (open.text.as_bytes(), open.tail());
                let before = n.saturating_sub(tail.len()).min(text.len());
                let mut last = text[text.len() - before..].to_vec();
                last.extend_from_slice(&tail[tail.len().saturating_sub(n)..]);
                last
            }
            _ => {
                let b = self.as_bytes();
                b[b.len().saturating_sub(n)..].to_vec()
            }
        }
    }

    /// The number of characters when it is known without counting.
    pub fn counted(&self) -> Option<usize> {
        if self.known_ascii() {
            Some(self.byte_len())
        } else {
            Some(self.chars.get()).filter(|&n| n != UNCOUNTED)
        }
    }

    /// Valid UTF-8 whose being ASCII is known: no pass over it (VA38).
    pub fn ascii(s: String, ascii: bool) -> Text {
        debug_assert_eq!(s.is_ascii(), ascii);
        Text::with(Repr::Utf8(s), if ascii { ASCII } else { NOT_ASCII })
    }

    /// Valid UTF-8 (a `String`): one pass to learn whether it is ASCII,
    /// none to check it (VA38). Bytes that may not be UTF-8 go through
    /// [`Text::new`].
    pub fn utf8(s: String) -> Text {
        Text::from(s)
    }

    /// Bytes `from..to` of `this` (character boundaries), which hold
    /// `chars` characters. A piece is a view of the bytes `this` shares,
    /// unless it is small or a small part of them: then it is copied
    /// (VA69). A piece of bytes that are not UTF-8 is a view when it
    /// holds one of the bytes outside UTF-8; otherwise it may be valid
    /// UTF-8, and is copied and looked at again (VA72).
    pub fn slice(this: &Rc<Text>, from: usize, to: usize, chars: usize) -> Rc<Text> {
        Text::piece(this, from, to, Some(chars))
    }

    /// Bytes `from..to` of `this` (character boundaries) after `gone`
    /// characters were cut off its ends: `this` itself when nothing was
    /// (VA73).
    pub fn cut(this: &Rc<Text>, from: usize, to: usize, gone: usize) -> Rc<Text> {
        if from == 0 && to == this.byte_len() {
            return this.clone();
        }
        Text::piece(this, from, to, this.counted().map(|n| n - gone))
    }

    /// `slice`, the number of characters given when it is known.
    fn piece(this: &Rc<Text>, from: usize, to: usize, chars: Option<usize>) -> Rc<Text> {
        let (root, base) = match &this.repr {
            Repr::Utf8(_) | Repr::Bytes(_) | Repr::Open(_) => (this, 0),
            Repr::View { root, lo, .. } => (root, *lo),
            Repr::Joined(j) => (this.laid_out(j), 0),
        };
        let (lo, hi) = (base + from, base + to);
        let whole = root.as_bytes().len();
        let small = to - from <= SMALL_PIECE || (to - from) * KEEP < whole;
        let piece = match root.as_str() {
            None if !small && root.holds_bad_byte(lo, hi) => Text::with(
                Repr::View {
                    root: root.clone(),
                    lo,
                    hi,
                },
                NOT_ASCII,
            ),
            // looked at again: it may be valid UTF-8
            None => Text::new(root.as_bytes()[lo..hi].to_vec()),
            Some(s) if small => {
                let s = s[lo..hi].to_string();
                // Copying looks at every byte anyway.
                let ascii = this.known_ascii() || s.is_ascii();
                Text::ascii(s, ascii)
            }
            Some(_) => {
                let ascii = if this.known_ascii() {
                    ASCII
                } else {
                    ASCII_UNKNOWN
                };
                Text::with(
                    Repr::View {
                        root: root.clone(),
                        lo,
                        hi,
                    },
                    ascii,
                )
            }
        };
        if let Some(chars) = chars {
            piece.chars.set(chars);
        }
        Rc::new(piece)
    }

    /// Whether bytes `lo..hi` (character boundaries) of this string, which
    /// is not UTF-8, are known to hold a byte outside UTF-8: its first or
    /// its last. A character of valid UTF-8 never holds one, so a piece
    /// with one is not UTF-8 whatever else it holds.
    fn holds_bad_byte(&self, lo: usize, hi: usize) -> bool {
        match &self.repr {
            Repr::Bytes(raw) if hi <= raw.first => false,
            Repr::Bytes(raw) => lo <= raw.first || (lo..hi).contains(&raw.last()),
            Repr::Open(open) => hi > open.text.len(),
            _ => false,
        }
    }

    /// `x` followed by `y`. Two valid UTF-8 texts are joined as text, with
    /// no check of the result, and the characters add up when `x` is
    /// counted (VA26, VA32, VA87). Otherwise `y` is put after a copy of
    /// `x` as `append` puts it (bytes outside UTF-8 may join into
    /// characters where the two meet).
    pub fn concat(x: &Text, y: &Text) -> Text {
        if let (Some(a), Some(b)) = (x.as_str(), y.as_str()) {
            let mut s = String::with_capacity(a.len() + b.len());
            s.push_str(a);
            s.push_str(b);
            let t = Text::ascii(s, x.is_ascii() && y.is_ascii());
            t.chars.set(x.counted_with(y));
            return t;
        }
        let mut b = Vec::with_capacity(x.byte_len() + y.byte_len());
        x.write(&mut b);
        let mut t = Text::new(b);
        if let Some(n) = x.counted() {
            t.chars.set(n);
        }
        let own = t.append(y);
        debug_assert!(own, "a text of its own grows");
        t
    }

    /// Puts the bytes after `out`, without laying out a text that ends
    /// in the middle of a character.
    fn write(&self, out: &mut Vec<u8>) {
        match &self.repr {
            Repr::Open(open) => {
                out.extend_from_slice(open.text.as_bytes());
                out.extend_from_slice(open.tail());
            }
            _ => out.extend_from_slice(self.as_bytes()),
        }
    }

    /// `this` followed by `y` with nothing copied but `y` (D192): for a
    /// long text another value holds, so `st.text + piece` in a loop that
    /// keeps `st` costs the pieces, whatever the bytes of the two are
    /// (D195). `None` when the two are copied instead: a short text, or a
    /// text another text was grown from already.
    pub fn join(this: &Rc<Text>, y: &Text) -> Option<Text> {
        let counted = this.counted();
        let after = |front: &Rc<Text>| Tail::after(front.clone(), y);
        let (tail, end, chars) = match &this.repr {
            Repr::Joined(j) => match j.flat.get() {
                Some(flat) => after(flat),
                None => {
                    let tail = j.tail().expect("a text not laid out has its tail");
                    match tail.push(j.len, y, counted) {
                        Pushed::Yes(end, chars) => (tail, end, chars),
                        Pushed::Forked => return None,
                        Pushed::Full => after(this.laid_out(j)),
                    }
                }
            },
            _ if this.byte_len() < JOIN_MIN => return None,
            _ => after(this),
        };
        let joined = Joined {
            tail: Cell::new(Some(tail)),
            len: this.byte_len() + y.byte_len(),
            flat: OnceCell::new(),
        };
        let t = Text::with(Repr::Joined(joined), this.ascii_with(y));
        t.whole.set(end == End::Text);
        t.chars.set(chars.unwrap_or(UNCOUNTED));
        Some(t)
    }

    /// Whether this text followed by `y` is ASCII, as far as it is known
    /// without looking at this text.
    fn ascii_with(&self, y: &Text) -> u8 {
        match (self.ascii.get(), y.is_ascii()) {
            (_, false) | (NOT_ASCII, _) => NOT_ASCII,
            (state, true) => state,
        }
    }

    /// The characters of this text followed by `y`, when this text is
    /// counted: `y` is counted then, as it is copied anyway (VA87). A
    /// text never counted is not read here to count it.
    fn counted_with(&self, y: &Text) -> usize {
        match self.counted() {
            Some(m) => m + y.char_len(),
            None => UNCOUNTED,
        }
    }

    /// Puts `y` after this text in place (a string held by one value
    /// only grows, `s = s + x`, VA32), whatever the bytes of the two are
    /// (VA88); false when it cannot, and nothing changed. A view becomes
    /// a string of its own first (`Text::own`). A joined text puts `y` on
    /// its tail, or grows the text it was laid out to; false when another
    /// text holds either.
    pub fn append(&mut self, y: &Text) -> bool {
        // A joined text not laid out yet stays so: `y` goes on its tail.
        if let Repr::Joined(j) = &self.repr
            && j.flat.get().is_none()
        {
            let tail = j.tail().expect("a text not laid out has its tail");
            match tail.push(j.len, y, self.counted()) {
                Pushed::Yes(end, chars) => {
                    self.ascii.set(self.ascii_with(y));
                    self.whole.set(end == End::Text);
                    self.chars.set(chars.unwrap_or(UNCOUNTED));
                    let Repr::Joined(j) = &mut self.repr else {
                        unreachable!("matched above")
                    };
                    j.len += y.byte_len();
                    return true;
                }
                Pushed::Forked => return false,
                Pushed::Full => {}
            }
        }
        match y.as_str() {
            Some(piece) if self.is_utf8() => {
                let (ascii, counted) = (self.ascii_with(y), self.counted_with(y));
                if !self.grow(piece) {
                    return false;
                }
                self.ascii.set(ascii);
                self.chars.set(counted);
                true
            }
            _ => self.append_bytes(y),
        }
    }

    /// `append` when this text or `y` is not UTF-8. Bytes outside UTF-8
    /// stay so whatever follows them, and `y` is put after them. A text
    /// that ends in the middle of a character, or valid text, may be
    /// text, such a text, or bytes after it: only `y` and the bytes of
    /// that character are looked at to tell. The characters are counted
    /// when this text was (VA87): the piece, and the few before it that
    /// it may have changed.
    fn append_bytes(&mut self, y: &Text) -> bool {
        if !self.own() {
            return false;
        }
        let counted = self.counted();
        let repr = std::mem::replace(&mut self.repr, Repr::Utf8(String::new()));
        let (repr, chars) = match repr {
            Repr::Bytes(mut raw) if !raw.open => {
                let (from, back) = seam(&raw.bytes);
                y.write(&mut raw.bytes);
                let chars = match counted {
                    Some(n) if y.is_utf8() => Some(n + y.char_len()),
                    Some(n) => Some(n - back + text::char_count(&raw.bytes[from..])),
                    None => None,
                };
                // valid text changes nothing before it
                if !y.is_utf8() && raw.last.get() != UNKNOWN {
                    match last_bad(&raw.bytes[from..]) {
                        Some(last) => raw.last.set(from + last),
                        None if raw.last.get() >= from => raw.last.set(UNKNOWN),
                        None => {}
                    }
                }
                (Repr::Bytes(raw), chars)
            }
            repr => {
                // the text, and the bytes of a character begun after it
                let (text, tail) = match repr {
                    Repr::Utf8(text) => (text, Vec::new()),
                    Repr::Open(open) => (open.text, open.tail[..usize::from(open.n)].to_vec()),
                    Repr::Bytes(mut raw) => {
                        let tail = raw.bytes.split_off(raw.first);
                        let text = String::from_utf8(raw.bytes);
                        (text.expect("valid up to the first error"), tail)
                    }
                    Repr::View { .. } | Repr::Joined(_) => unreachable!("`own`"),
                };
                let before = counted.map(|n| n - tail.len());
                let (repr, rest) = match (&y.repr, tail.is_empty()) {
                    // nothing to put together: no pass over `y`
                    (Repr::Open(more), true) => {
                        let mut text = text;
                        text.push_str(&more.text);
                        let open = Open::new(text, more.tail());
                        (Repr::Open(Box::new(open)), None)
                    }
                    (_, true) => (put_after(text, y.as_bytes()), None),
                    (_, false) => {
                        let mut rest = tail;
                        y.write(&mut rest);
                        (put_after(text, &rest), Some(rest))
                    }
                };
                let chars = before.map(|n| match &rest {
                    Some(rest) => n + text::char_count(rest),
                    None => n + y.char_len(),
                });
                (repr, chars)
            }
        };
        self.repr = repr;
        // A character put together is not ASCII, and neither is a byte
        // outside UTF-8.
        self.ascii.set(NOT_ASCII);
        self.chars.set(chars.unwrap_or(UNCOUNTED));
        // The characters near the end may have changed.
        self.seek.take();
        true
    }

    /// Bytes `lo..hi` of `root`, valid UTF-8, as a string of their own.
    /// When they start the text and nothing else holds it, they are its
    /// own buffer cut short (VM69): text cut at its end and added to
    /// again is not copied each time.
    fn take(root: Rc<Text>, lo: usize, hi: usize) -> String {
        let root = match Rc::try_unwrap(root) {
            Ok(Text {
                repr: Repr::Utf8(mut s),
                ..
            }) if lo == 0 => {
                s.truncate(hi);
                return s;
            }
            Ok(own) => Rc::new(own),
            Err(root) => root,
        };
        root.as_str().expect("valid UTF-8")[lo..hi].to_string()
    }

    /// `take` of a root that is not UTF-8. Bytes that nothing makes UTF-8
    /// stay so when what shows it is kept: the four bytes from the first
    /// one outside UTF-8. Otherwise the bytes are looked at again.
    fn take_bytes(root: Rc<Text>, lo: usize, hi: usize) -> Repr {
        let root = match Rc::try_unwrap(root) {
            Ok(Text {
                repr: Repr::Bytes(mut raw),
                ..
            }) if lo == 0 && !raw.open && hi >= raw.first + 4 => {
                raw.bytes.truncate(hi);
                if raw.last.get() >= hi {
                    raw.last.set(UNKNOWN);
                }
                return Repr::Bytes(raw);
            }
            Ok(own) => Rc::new(own),
            Err(root) => root,
        };
        Text::new(root.as_bytes()[lo..hi].to_vec()).repr
    }

    /// Makes the bytes this text's own, to be grown: a joined text
    /// becomes the string it is laid out to, a view the bytes it views
    /// (`take`). False, and nothing changed, when another value holds the
    /// string a joined text is laid out to, or the text a long view is a
    /// piece of.
    fn own(&mut self) -> bool {
        if let Repr::Joined(j) = &self.repr {
            self.laid_out(j);
        }
        if let Repr::Joined(j) = &mut self.repr {
            let flat = j.flat.take().expect("laid out above");
            match Rc::try_unwrap(flat) {
                Ok(own) => self.repr = own.repr,
                Err(flat) => {
                    let _ = j.flat.set(flat);
                    return false;
                }
            }
        }
        // A long piece of a text another value holds is not copied: the
        // caller puts what it adds on a tail after it (`join`).
        if let Repr::View { root, hi, lo } = &self.repr
            && Rc::strong_count(root) > 1
            && hi - lo >= JOIN_MIN
        {
            return false;
        }
        if matches!(self.repr, Repr::View { .. }) {
            let view = std::mem::replace(&mut self.repr, Repr::Utf8(String::new()));
            let Repr::View { root, lo, hi } = view else {
                unreachable!("matched above")
            };
            self.repr = if root.is_utf8() {
                Repr::Utf8(Text::take(root, lo, hi))
            } else {
                Text::take_bytes(root, lo, hi)
            };
        }
        true
    }

    /// `append` of text to text, the bytes alone: what is known of the
    /// characters is the caller's to set.
    fn grow(&mut self, piece: &str) -> bool {
        if !self.own() {
            return false;
        }
        let Repr::Utf8(a) = &mut self.repr else {
            return false;
        };
        a.push_str(piece);
        // The marks were made for the shorter text; the cursor stays good.
        if let Some(seek) = self.seek.get_mut() {
            seek.marks.take();
        }
        true
    }

    /// The number of characters, counted the first time it is asked.
    pub fn char_len(&self) -> usize {
        if let Some(n) = self.counted() {
            return n;
        }
        let n = match self.as_str() {
            Some(s) => {
                let n = s.chars().count();
                // Valid UTF-8 has as many characters as bytes only when
                // it is ASCII.
                self.ascii.set(if n == s.len() { ASCII } else { NOT_ASCII });
                n
            }
            None => text::char_count(self.as_bytes()),
        };
        self.chars.set(n);
        n
    }

    /// The byte offset of the `n`th character from byte `from` (a
    /// character boundary), or the length past the end. Only the part
    /// up to it is read.
    pub fn byte_at(&self, from: usize, n: usize) -> usize {
        let b = self.as_bytes();
        if self.known_ascii() {
            from.saturating_add(n).min(b.len())
        } else if self.is_utf8() {
            from + text::utf8_offset(&b[from..], n).unwrap_or(b.len() - from)
        } else {
            from + text::byte_at(&b[from..], n)
        }
    }

    /// The byte offset of character `n`, or the length past the end. It
    /// reads on from the character looked up last (VA35), back from it or
    /// from the end when that is near, and from the marks once a lookup
    /// went far back (VA68): a loop of `s[i]` in any order reads a few
    /// characters each.
    pub fn offset_of(&self, n: usize) -> usize {
        let len = self.as_bytes().len();
        if self.known_ascii() {
            return n.min(len);
        }
        let total = self.counted();
        if total.is_some_and(|t| n >= t) {
            return len;
        }
        // Near the start of a string not looked into yet: from the start,
        // remembering nothing (a slice looks up its first characters).
        match self.seek.get() {
            Some(seek) => self.seek_to(seek, n, total),
            None if n <= STRIDE => self.byte_at(0, n),
            None => self.seek_to(self.seek.get_or_init(Box::default), n, total),
        }
    }

    /// `offset_of` with what the string remembers.
    fn seek_to(&self, seek: &Seek, n: usize, total: Option<usize>) -> usize {
        let len = self.as_bytes().len();
        let (k, b) = seek.cursor.get();
        // the common case first: reading on a little from the cursor
        let walk = if n >= k && n - k <= STRIDE {
            Walk::Ahead(k, b)
        } else {
            self.far(seek, n, k, b, total)
        };
        let at = match walk {
            Walk::Ahead(from_char, from) => self.byte_at(from, n - from_char),
            Walk::Back(from, m) if self.is_utf8() => back(self.as_bytes(), from, m),
            Walk::Back(from, m) => back_any(self.as_bytes(), from, m),
        };
        if at < len {
            seek.cursor.set((n, at));
        }
        at
    }

    /// How `offset_of` reaches character `n` (before `total`, if counted)
    /// that is not just ahead of the cursor, character `k` at byte `b`.
    fn far(&self, seek: &Seek, n: usize, k: usize, b: usize, total: Option<usize>) -> Walk {
        let len = self.as_bytes().len();
        // (characters to read, how). Bytes outside UTF-8 are walked back
        // over too (VA84): which way is nearest does not depend on them.
        let mut best = (n, Walk::Ahead(0, 0));
        if n >= k && n - k < best.0 {
            best = (n - k, Walk::Ahead(k, b));
        }
        if n < k && k - n < best.0 {
            best = (k - n, Walk::Back(b, k - n));
        }
        if let Some(t) = total
            && t - n < best.0
        {
            best = (t - n, Walk::Back(len, t - n));
        }
        if best.0 <= STRIDE {
            best.1
        } else if let Some(marks) = seek.marks.get() {
            Self::at_mark(marks, n)
        } else if n >= k {
            // Reading on never makes the marks: one pass, as before.
            best.1
        } else {
            let marks = seek.marks.get_or_init(|| self.make_marks());
            Self::at_mark(marks, n)
        }
    }

    fn at_mark(marks: &[usize], n: usize) -> Walk {
        let j = (n / STRIDE).min(marks.len() - 1);
        Walk::Ahead(j * STRIDE, marks[j])
    }

    /// The byte offset of characters 0, `STRIDE`, 2 × `STRIDE` … in one
    /// pass.
    fn make_marks(&self) -> Box<[usize]> {
        let len = self.as_bytes().len();
        let mut marks = Vec::with_capacity(len / STRIDE / 2 + 1);
        let mut at = 0;
        loop {
            marks.push(at);
            at = self.byte_at(at, STRIDE);
            if at >= len {
                return marks.into_boxed_slice();
            }
        }
    }

    /// The text for a message; bytes outside UTF-8 become U+FFFD.
    pub fn lossy(&self) -> std::borrow::Cow<'_, str> {
        text::lossy(self.as_bytes())
    }

    /// Whether this is a joined text whose bytes are not laid out yet.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> bool {
        matches!(&self.repr, Repr::Joined(j) if j.flat.get().is_none())
    }

    /// The bytes this text keeps alive: those of its tail while it is
    /// not laid out.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        match &self.repr {
            Repr::Joined(j) => match j.tail() {
                Some(tail) => {
                    let pieces = tail.0.borrow();
                    pieces.front.byte_len() + pieces.more.capacity()
                }
                None => self.laid_out(j).kept(),
            },
            Repr::View { root, .. } => root.kept(),
            Repr::Utf8(s) => s.capacity(),
            Repr::Bytes(raw) => raw.bytes.capacity(),
            Repr::Open(open) => open.text.capacity(),
        }
    }

    /// Whether `self` keeps the bytes of `other` alive (a view of them).
    #[cfg(test)]
    pub(crate) fn views(&self, other: &Rc<Text>) -> bool {
        matches!(&self.repr, Repr::View { root, .. } if Rc::ptr_eq(root, other))
    }
}

/// How `Text::offset_of` reaches a character: reading on from a character
/// number at a byte offset, or back over a number of characters from a
/// byte offset (valid UTF-8 only).
#[derive(Clone, Copy)]
enum Walk {
    Ahead(usize, usize),
    Back(usize, usize),
}

/// The offset `m` characters before byte `from` of valid UTF-8 `b`.
fn back(b: &[u8], mut from: usize, m: usize) -> usize {
    for _ in 0..m {
        from -= 1;
        while b[from] & 0xC0 == 0x80 {
            from -= 1;
        }
    }
    from
}

/// `back` for bytes that are not all UTF-8: `from` is where a character
/// starts (or the end), and the character before it is the valid one
/// that ends there, else the one byte (`text::last`).
fn back_any(b: &[u8], mut from: usize, m: usize) -> usize {
    for _ in 0..m {
        // `last` reads four bytes at most
        let near = &b[from.saturating_sub(4)..from];
        from -= text::last(near).map_or(1, text::Unit::byte_len);
    }
    from
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        let ascii = if s.is_ascii() { ASCII } else { NOT_ASCII };
        Text::with(Repr::Utf8(s), ascii)
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        Text::from(s.to_string())
    }
}

impl From<Vec<u8>> for Text {
    fn from(b: Vec<u8>) -> Text {
        Text::new(b)
    }
}

impl Deref for Text {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl AsRef<[u8]> for Text {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl Borrow<[u8]> for Text {
    fn borrow(&self) -> &[u8] {
        self.as_bytes()
    }
}

/// The lengths are asked first: a joined text is not laid out to learn
/// that it differs from a text of another length (`s == ""`).
impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        self.byte_len() == other.byte_len() && self.as_bytes() == other.as_bytes()
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.byte_len() == other.len() && self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Text) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Byte order, which is code point order for valid UTF-8.
impl Ord for Text {
    fn cmp(&self, other: &Text) -> Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

impl Hash for Text {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.as_bytes().hash(h)
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&fung_front::consts::quote_bytes(self.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string carries one word for its lookups until it is looked into
    /// past its first characters: most strings are never.
    #[test]
    fn a_string_stays_small() {
        assert!(
            std::mem::size_of::<Text>() <= 56,
            "{}",
            std::mem::size_of::<Text>()
        );
    }

    #[test]
    fn a_string_knows_what_its_bytes_are() {
        let ascii = Text::from("abc");
        let utf8 = Text::from("é");
        let bytes = Text::new(b"a\xff".to_vec());
        assert!(ascii.is_ascii() && ascii.is_utf8());
        assert!(!utf8.is_ascii() && utf8.is_utf8());
        assert!(!bytes.is_utf8());
        assert_eq!(utf8.as_str(), Some("é"));
        assert_eq!(bytes.as_str(), None);
        assert_eq!(bytes.char_len(), 2);
        assert_eq!(Text::new("é".as_bytes().to_vec()), utf8);
        assert_eq!(format!("{bytes:?}"), r#""a\xff""#);
    }

    /// The character offsets of `t`, walked from the start.
    fn offsets(t: &Text) -> Vec<usize> {
        let mut at = vec![0];
        let mut b = t.as_bytes();
        while let Some(u) = text::first(b) {
            b = &b[u.byte_len()..];
            at.push(t.len() - b.len());
        }
        at
    }

    /// `Text::slice` of `t`'s characters `lo..hi`, as `x[lo..hi]` cuts it.
    fn cut(t: &Rc<Text>, lo: usize, hi: usize) -> Rc<Text> {
        let (from, to) = (t.offset_of(lo), t.offset_of(hi));
        Text::slice(t, from, to, hi - lo)
    }

    #[test]
    fn a_big_piece_is_a_view_and_a_small_one_a_copy() {
        let big = Rc::new(Text::from("\u{d55c}a".repeat(1000)));
        let n = big.char_len();
        // three quarters, and a view of a view: both of the one buffer
        let half = cut(&big, 500, n);
        assert!(half.views(&big));
        assert_eq!(half.as_str(), Some(&"\u{d55c}a".repeat(750)[..]));
        assert_eq!(half.char_len(), 1500);
        let quarter = cut(&half, 500, 1500);
        assert!(quarter.views(&big));
        assert_eq!(quarter.as_bytes(), &big.as_bytes()[2000..]);
        // under a quarter of the buffer, or a few bytes: copies
        let tenth = cut(&quarter, 800, 1000);
        assert!(!tenth.views(&big) && !tenth.views(&quarter));
        assert_eq!(tenth.as_bytes(), &big.as_bytes()[3600..]);
        let few = cut(&half, 0, 4);
        assert!(!few.views(&big));
        assert_eq!(few.as_str(), Some("\u{d55c}a\u{d55c}a"));
        // an ASCII piece of a non-ASCII text is found ASCII when asked
        let mixed = Rc::new(Text::from(format!("\u{d55c}{}", "a".repeat(400))));
        let tail = cut(&mixed, 1, 401);
        assert!(tail.views(&mixed));
        assert!(tail.is_ascii());
        // bytes outside UTF-8 are copied and looked at again
        let bytes = Rc::new(Text::new([b"\xff".as_slice(), &[b'a'; 200]].concat()));
        let valid = cut(&bytes, 1, 201);
        assert!(valid.is_utf8() && valid.is_ascii() && !valid.views(&bytes));
    }

    #[test]
    fn a_view_grows_as_a_string_of_its_own() {
        let big = Rc::new(Text::from("\u{d55c}".repeat(300)));
        let mut piece = Rc::unwrap_or_clone(cut(&big, 10, 300));
        assert!(piece.append(&Text::from("b")));
        assert!(!piece.views(&big));
        assert_eq!(piece.char_len(), 291);
        assert_eq!(
            piece.as_str(),
            Some(&format!("{}b", "\u{d55c}".repeat(290))[..])
        );
        assert_eq!(big.char_len(), 300);
    }

    /// A piece put after a text whose characters are counted is counted as
    /// it is copied (VA87): `len` of text gathered in a loop never reads
    /// the whole of it again, ASCII or not.
    #[test]
    fn a_piece_put_after_a_counted_text_is_counted() {
        // in place
        let mut own = Text::from("\u{ac00}\u{b098}");
        assert_eq!(own.char_len(), 2);
        assert!(own.append(&Text::from("\u{b2e4}\u{b77c}\n")));
        assert_eq!(own.counted(), Some(5));
        // copied
        let x = Text::from("\u{ac00}");
        assert_eq!(x.char_len(), 1);
        let piece = Text::from("\u{b098}!");
        assert_eq!(Text::concat(&x, &piece).counted(), Some(3));
        assert_eq!(piece.counted(), Some(2));
        // on a tail
        let base = Rc::new(Text::from("\u{ac00}".repeat(JOIN_MIN)));
        assert_eq!(base.char_len(), JOIN_MIN);
        let more = joined(&base, "\u{b098}\u{b2e4}");
        assert!(more.pending());
        assert_eq!(more.counted(), Some(JOIN_MIN + 2));
        assert_eq!(
            more.char_len(),
            more.as_str().expect("text").chars().count()
        );
        // a text never counted is not read to count it
        let mut never = Text::from("\u{ac00}");
        assert!(never.append(&Text::from("\u{b098}")));
        assert_eq!(never.counted(), None);
        assert_eq!(never.char_len(), 2);
    }

    /// The front of a text, held alone with the text let go, grows in the
    /// buffer it views (VM69): `trim_right(doc) + more` in a loop copies
    /// `doc` only when its room runs out.
    #[test]
    fn a_front_view_held_alone_grows_in_the_buffer_it_views() {
        let big = Rc::new(Text::from("\u{d55c}".repeat(300)));
        let at = big.as_bytes().as_ptr();
        let mut front = Rc::unwrap_or_clone(cut(&big, 0, 290));
        assert!(front.views(&big));
        drop(big);
        let room = front.kept();
        assert!(front.append(&Text::from("b")));
        assert_eq!(front.as_bytes().as_ptr(), at);
        assert_eq!(front.kept(), room);
        assert_eq!(front.char_len(), 291);
        assert_eq!(
            front.as_str(),
            Some(&format!("{}b", "\u{d55c}".repeat(290))[..])
        );
        // the text is still held: it keeps its bytes
        let big = Rc::new(Text::from("\u{d55c}".repeat(300)));
        let mut front = Rc::unwrap_or_clone(cut(&big, 0, 290));
        assert!(front.append(&Text::from("b")));
        assert_ne!(front.as_bytes().as_ptr(), big.as_bytes().as_ptr());
        assert_eq!(big.as_str(), Some(&"\u{d55c}".repeat(300)[..]));
        // a view that does not start the text: its bytes are moved
        let big = Rc::new(Text::from("\u{d55c}".repeat(300)));
        let mut back = Rc::unwrap_or_clone(cut(&big, 10, 300));
        drop(big);
        assert!(back.append(&Text::from("b")));
        assert_eq!(
            back.as_str(),
            Some(&format!("{}b", "\u{d55c}".repeat(290))[..])
        );
    }

    /// `b` as a text with room to grow.
    fn roomy(b: &[u8]) -> Text {
        let mut v = Vec::with_capacity(4096);
        v.extend_from_slice(b);
        Text::new(v)
    }

    /// A text held alone grows in place whatever its bytes are (VA88):
    /// text in another encoding gathered in a loop is not copied each
    /// time, and what is known of its characters is kept.
    #[test]
    fn bytes_outside_utf8_grow_in_place() {
        // never UTF-8 again: a piece of text, a piece of bytes
        let mut t = roomy(b"caf\xe9");
        let at = t.as_bytes().as_ptr();
        assert_eq!(t.char_len(), 4);
        assert!(t.append(&Text::from(" au lait\n")));
        assert!(t.append(&Text::new(b"th\xe9\n".to_vec())));
        assert_eq!(t.as_bytes(), b"caf\xe9 au lait\nth\xe9\n");
        assert_eq!(t.as_bytes().as_ptr(), at);
        assert!(!t.is_utf8());
        assert_eq!(t.counted(), Some(17));
        // text, and bytes put after it
        let mut t = roomy(b"abc");
        let at = t.as_bytes().as_ptr();
        assert!(t.append(&Text::new(b"\xff!".to_vec())));
        assert_eq!(t.as_bytes(), b"abc\xff!");
        assert_eq!(t.as_bytes().as_ptr(), at);
        assert!(!t.is_utf8());
        assert_eq!(t.counted(), Some(5));
    }

    /// A character that arrives in pieces (text read a block at a time):
    /// the text is UTF-8 again once the character is whole, and nothing
    /// before the piece is read to learn that.
    #[test]
    fn a_character_put_together_from_pieces_is_text_again() {
        let mut t = roomy(b"a");
        let at = t.as_bytes().as_ptr();
        let steps: [(&[u8], bool, usize); 4] = [
            (b"\xed", false, 2),
            (b"\x95", false, 3),
            (b"\x9c\xea", false, 3),
            (b"\xb8\x80!", true, 4),
        ];
        for (piece, utf8, chars) in steps {
            assert!(t.append(&Text::new(piece.to_vec())), "{piece:?}");
            assert_eq!(t.is_utf8(), utf8, "{piece:?}");
            assert_eq!(t.counted(), Some(chars), "{piece:?}");
            assert_eq!(t.byte_len(), t.clone().into_bytes().len());
        }
        assert_eq!(t.as_str(), Some("a\u{d55c}\u{ae00}!"));
        assert_eq!(t.as_bytes().as_ptr(), at);
        // the pieces of a text cut in a character read as its bytes
        let cut = Text::new("\u{d55c}".as_bytes()[..2].to_vec());
        assert_eq!(cut.as_bytes(), b"\xed\x95");
        assert_eq!((cut.is_utf8(), cut.char_len()), (false, 2));
        // a byte that ends the hope: bytes for good
        let mut t = roomy(b"a\xed\x95");
        assert!(t.append(&Text::from("b")));
        assert!(t.append(&Text::new(b"\x9c".to_vec())));
        assert_eq!(t.as_bytes(), b"a\xed\x95b\x9c");
        assert!(!t.is_utf8());
        assert_eq!(t.char_len(), 5);
    }

    /// The last byte outside UTF-8 that a text remembers may be the start
    /// of a character at its end. Once bytes put after it make that a
    /// character, a piece that holds it is text.
    #[test]
    fn a_byte_remembered_as_outside_utf8_is_forgotten_when_it_becomes_text() {
        let mut b = vec![0xff];
        b.extend_from_slice(&[b'a'; 200]);
        b.extend_from_slice(b"\xed\x95");
        let mut t = Rc::new(Text::new(b));
        let piece = Text::slice(&t, 1, 203, 202);
        assert!(piece.views(&t) && !piece.is_utf8());
        drop(piece);
        let own = Rc::get_mut(&mut t).expect("held alone");
        assert!(own.append(&Text::new(b"\x9c".to_vec())));
        let piece = Text::slice(&t, 1, 204, 201);
        assert_eq!(
            piece.as_str(),
            Some(&format!("{}\u{d55c}", "a".repeat(200))[..])
        );
        // and one still there is still known
        let own = Rc::get_mut(&mut t).expect("held alone");
        assert!(own.append(&Text::new(b"\xfe".to_vec())));
        let piece = Text::slice(&t, 1, 205, 202);
        assert!(piece.views(&t) && !piece.is_utf8());
    }

    /// `x + y` as the VM adds two strings (`arith::add_text`): in place
    /// when nothing else holds `x`, on a tail, or copied.
    fn plus(mut x: Rc<Text>, y: &Text) -> Rc<Text> {
        if let Some(t) = Rc::get_mut(&mut x)
            && t.append(y)
        {
            return x;
        }
        match Text::join(&x, y) {
            Some(t) => Rc::new(t),
            None => Rc::new(Text::concat(&x, y)),
        }
    }

    /// The byte offset of every character of `b`, and its length.
    fn bounds(b: &[u8]) -> Vec<usize> {
        let mut at = vec![0];
        let mut rest = b;
        while let Some(u) = text::first(rest) {
            rest = &rest[u.byte_len()..];
            at.push(b.len() - rest.len());
        }
        at
    }

    /// What a text says of itself without reading its bytes agrees with
    /// the bytes it should have.
    fn agrees(t: &Text, want: &[u8], what: &str) {
        assert_eq!(t.byte_len(), want.len(), "{what}: bytes");
        let utf8 = std::str::from_utf8(want).is_ok();
        assert_eq!(t.is_utf8(), utf8, "{what}: UTF-8 {want:?}");
        if let Some(n) = t.counted() {
            assert_eq!(n, text::char_count(want), "{what}: characters {want:?}");
        }
        assert!(!t.known_ascii() || want.is_ascii(), "{what}: ASCII");
    }

    /// Texts made by random runs of the operations that make one (`+` on
    /// a text held alone or shared, cuts at either end, slices), in every
    /// representation and with the questions that make a text remember
    /// something asked at random, read as the bytes a plain buffer would
    /// hold (D195). A text held aside never changes.
    #[test]
    fn texts_made_any_way_read_as_their_bytes() {
        let long = "long line of text, \u{d55c}\u{ae00} too. ".repeat(140);
        let pieces: Vec<&[u8]> = vec![
            b"",
            b"a",
            b"plain text\n",
            b"  \n",
            "\u{d55c}\u{ae00}".as_bytes(),
            "caf\u{e9} ".as_bytes(),
            "\u{1f600}".as_bytes(),
            b"caf\xe9 ",
            b"\xff",
            b"\xed",
            b"\x95",
            b"\x9c",
            b"\xed\x95",
            b"\x95\x9c!",
            b"\xf0",
            b"\xf0\x9f",
            b"\x9f\x98",
            b"\x98\x80",
            b"\x80",
            b"x\xe2\x82",
            b"\xac.",
            long.as_bytes(),
        ];
        let mut seed = 0x2026_1231_u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % n
        };
        for walk in 0..400 {
            let mut want: Vec<u8> = pieces[next(pieces.len())].to_vec();
            let mut cur = Rc::new(Text::new(want.clone()));
            let mut held: Vec<(Rc<Text>, Vec<u8>)> = Vec::new();
            for step in 0..80 {
                let what = format!("walk {walk} step {step}");
                match next(20) {
                    0..=8 => {
                        let piece = pieces[next(pieces.len())];
                        let y = Text::new(piece.to_vec());
                        if next(3) == 0 {
                            y.char_len();
                        }
                        cur = plus(cur, &y);
                        want.extend_from_slice(piece);
                    }
                    9 | 10 => {
                        if held.len() == 3 {
                            held.remove(0);
                        }
                        held.push((cur.clone(), want.clone()));
                    }
                    11 => held.clear(),
                    12 => {
                        // off the end, as `trim_right` cuts
                        let at = bounds(&want);
                        let gone = next(4).min(at.len() - 1);
                        let to = at[at.len() - 1 - gone];
                        cur = Text::cut(&cur, 0, to, gone);
                        want.truncate(to);
                    }
                    13 => {
                        // off the front
                        let at = bounds(&want);
                        let gone = next(4).min(at.len() - 1);
                        cur = Text::cut(&cur, at[gone], want.len(), gone);
                        want.drain(..at[gone]);
                    }
                    14 => {
                        // a slice
                        let at = bounds(&want);
                        let lo = next(at.len());
                        let hi = lo + next(at.len() - lo);
                        cur = Text::slice(&cur, at[lo], at[hi], hi - lo);
                        want = want[at[lo]..at[hi]].to_vec();
                    }
                    15 => assert_eq!(cur.char_len(), text::char_count(&want), "{what}"),
                    16 => assert_eq!(cur.as_bytes(), &want[..], "{what}"),
                    17 => assert_eq!(cur.is_ascii(), want.is_ascii(), "{what}"),
                    18 => {
                        let at = bounds(&want);
                        let i = next(at.len() + 1);
                        let there = at.get(i).copied().unwrap_or(want.len());
                        assert_eq!(cur.offset_of(i), there, "{what}: character {i}");
                    }
                    _ => {
                        let copy = Text::clone(&cur);
                        assert_eq!(copy.into_bytes(), want, "{what}");
                    }
                }
                agrees(&cur, &want, &what);
            }
            assert_eq!(cur.as_bytes(), &want[..], "walk {walk}");
            assert_eq!(cur.char_len(), text::char_count(&want), "walk {walk}");
            for (t, was) in &held {
                agrees(t, was, "held");
                assert_eq!(t.as_bytes(), &was[..], "walk {walk}: a text held aside");
            }
        }
    }

    /// `x` with `piece` put after it, as `+` does when another value
    /// holds `x` too.
    fn joined(x: &Rc<Text>, piece: &str) -> Text {
        Text::join(x, &Text::from(piece)).expect("joined")
    }

    #[test]
    fn a_piece_put_after_a_shared_long_text_copies_nothing() {
        let base = Rc::new(Text::from("a".repeat(JOIN_MIN)));
        let more = joined(&base, "xyz");
        // what is known without laying the bytes out
        assert!(more.pending());
        assert_eq!(more.byte_len(), JOIN_MIN + 3);
        assert_eq!(more.counted(), Some(JOIN_MIN + 3));
        assert_eq!(more.char_len(), JOIN_MIN + 3);
        assert!(more.is_ascii() && more.is_utf8());
        assert!(more.pending());
        // the first read lays them out, once
        assert_eq!(
            more.as_str(),
            Some(&format!("{}xyz", "a".repeat(JOIN_MIN))[..])
        );
        assert!(!more.pending());
        assert_eq!(more.as_bytes().len(), JOIN_MIN + 3);
        assert_eq!(base.as_bytes().len(), JOIN_MIN);
    }

    #[test]
    fn a_short_text_is_copied() {
        let short = Rc::new(Text::from("a".repeat(JOIN_MIN - 1)));
        assert!(Text::join(&short, &Text::from("x")).is_none());
        let bytes = Rc::new(Text::new(
            [b"\xff".as_slice(), &[b'a'; JOIN_MIN - 2]].concat(),
        ));
        assert!(Text::join(&bytes, &Text::from("x")).is_none());
    }

    /// Bytes outside UTF-8 go on a tail too (D195): text in another
    /// encoding kept in a map and added to in a loop costs the pieces.
    /// Each text on the tail knows whether its own bytes are UTF-8 and
    /// how many characters they are, without a read.
    #[test]
    fn bytes_outside_utf8_are_put_on_a_tail() {
        let base = Rc::new(Text::new(
            [b"caf\xe9 ".as_slice(), &[b'a'; JOIN_MIN]].concat(),
        ));
        assert_eq!(base.char_len(), JOIN_MIN + 5);
        let one = Rc::new(Text::join(&base, &Text::from("au lait\n")).expect("joined"));
        let two = Text::join(&one, &Text::new(b"th\xe9\n".to_vec())).expect("joined");
        assert!(one.pending() && two.pending());
        assert!(!one.is_utf8() && !two.is_utf8());
        assert_eq!(one.counted(), Some(JOIN_MIN + 13));
        assert_eq!(two.counted(), Some(JOIN_MIN + 17));
        assert!(two.pending());
        assert!(two.as_bytes().ends_with(b"aau lait\nth\xe9\n"));
        assert!(one.as_bytes().ends_with(b"aau lait\n"));
        assert_eq!(base.byte_len(), JOIN_MIN + 5);
        // text, and bytes put after it
        let base = Rc::new(Text::from("a".repeat(JOIN_MIN)));
        let more = Text::join(&base, &Text::new(b"\xff".to_vec())).expect("joined");
        assert!(more.pending() && !more.is_utf8() && !more.is_ascii());
        assert_eq!(more.counted(), Some(JOIN_MIN + 1));
        assert!(more.as_bytes().ends_with(b"a\xff"));
    }

    /// A character put on a tail in pieces: the texts that end inside it
    /// are not UTF-8, the one that ends after it is.
    #[test]
    fn a_character_put_on_a_tail_in_pieces_is_text_again() {
        let base = Rc::new(Text::from("\u{ac00}".repeat(JOIN_MIN)));
        assert_eq!(base.char_len(), JOIN_MIN);
        let bytes = |b: &[u8]| Text::new(b.to_vec());
        let one = Rc::new(Text::join(&base, &bytes(b"\xed")).expect("joined"));
        let two = Rc::new(Text::join(&one, &bytes(b"\x95")).expect("joined"));
        let three = Rc::new(Text::join(&two, &bytes(b"\x9c!")).expect("joined"));
        let four = Rc::new(Text::join(&three, &bytes(b"\x80")).expect("joined"));
        let all = [&one, &two, &three, &four];
        assert!(all.iter().all(|t| t.pending()));
        assert_eq!(all.map(|t| t.is_utf8()), [false, false, true, false]);
        let chars = [1, 2, 2, 3].map(|n| Some(JOIN_MIN + n));
        assert_eq!(all.map(|t| t.counted()), chars);
        let want = format!("{}\u{d55c}!", "\u{ac00}".repeat(JOIN_MIN));
        assert_eq!(three.as_str(), Some(&want[..]));
        assert_eq!(four.as_bytes(), [want.as_bytes(), b"\x80"].concat());
        assert_eq!(two.as_bytes(), &want.as_bytes()[..want.len() - 2]);
        assert_eq!(all.map(|t| t.is_utf8()), [false, false, true, false]);
    }

    /// A long front of a text another value holds is not copied to be
    /// added to: the piece goes on a tail after it (D195). Once the text
    /// is let go the tail is laid out in the buffer the front views.
    #[test]
    fn a_front_view_of_a_shared_text_is_put_on_a_tail() {
        let big = Rc::new(Text::from("\u{d55c}".repeat(JOIN_MIN)));
        let at = big.as_bytes().as_ptr();
        let n = big.char_len();
        let mut front = cut(&big, 0, n - 2);
        assert!(front.views(&big));
        // held by the view and by `big`: not in place, and not copied
        assert!(
            !Rc::get_mut(&mut front)
                .expect("held alone")
                .append(&Text::from("b"))
        );
        assert!(front.views(&big));
        let more = plus(front, &Text::from("b"));
        assert!(more.pending());
        assert_eq!(more.counted(), Some(n - 1));
        drop(big);
        let want = format!("{}b", "\u{d55c}".repeat(n - 2));
        assert_eq!(more.as_str(), Some(&want[..]));
        assert_eq!(more.as_bytes().as_ptr(), at);
        // a short one is copied, as before
        let small = Rc::new(Text::from("\u{d55c}".repeat(300)));
        let mut front = Rc::unwrap_or_clone(cut(&small, 0, 290));
        assert!(front.append(&Text::from("b")));
        assert!(!front.views(&small));
    }

    #[test]
    fn texts_grown_one_from_another_share_one_tail() {
        let mut want = vec!["\u{d55c}".repeat(JOIN_MIN)];
        let mut all = vec![Rc::new(Text::from(want[0].clone()))];
        for i in 0..40 {
            let piece = format!("line {i} \u{e9}\n");
            let next = joined(all.last().expect("one"), &piece);
            want.push(format!("{}{piece}", want[i]));
            all.push(Rc::new(next));
        }
        assert!(all[1..].iter().all(|t| t.pending()));
        // The characters add up: the base was counted, the pieces are short.
        all[0].char_len();
        let last = joined(&all[40], "!");
        assert_eq!(last.counted(), None);
        // each reads as its own text, whichever is read first
        for i in [20, 40, 1, 39, 0] {
            assert_eq!(all[i].as_str(), Some(&want[i][..]), "text {i}");
            assert_eq!(all[i].char_len(), want[i].chars().count());
        }
        assert_eq!(last.as_str(), Some(&format!("{}!", want[40])[..]));
        assert!(all[2].pending());
    }

    #[test]
    fn a_second_piece_after_the_same_text_is_copied() {
        let base = Rc::new(Text::from("a".repeat(JOIN_MIN)));
        let one = Rc::new(joined(&base, "one"));
        let two = joined(&one, "two");
        // `one` is not the end of the tail any more
        assert!(Text::join(&one, &Text::from("three")).is_none());
        assert!(one.as_str().is_some_and(|s| s.ends_with("aone")));
        assert!(two.as_str().is_some_and(|s| s.ends_with("aonetwo")));
        // laid out, it is the front of a tail of its own
        let three = joined(&one, "three");
        assert!(three.pending());
        assert!(three.as_str().is_some_and(|s| s.ends_with("aonethree")));
    }

    #[test]
    fn laying_out_grows_the_front_in_place_when_nothing_else_holds_it() {
        let mut room = String::with_capacity(4 * JOIN_MIN);
        room.push_str(&"a".repeat(JOIN_MIN));
        let base = Rc::new(Text::from(room));
        let at = base.as_bytes().as_ptr();
        let more = Rc::new(joined(&base, "xyz"));
        drop(base);
        assert_eq!(more.as_bytes().as_ptr(), at);
        // a laid-out text is the front of the next tail, and grows the
        // same way once the older text is gone
        let again = joined(&more, "!");
        drop(more);
        assert_eq!(again.as_bytes().as_ptr(), at);
        assert_eq!(
            again.as_str(),
            Some(&format!("{}xyz!", "a".repeat(JOIN_MIN))[..])
        );
        // while another value holds the front, it is copied
        let base = Rc::new(Text::from("b".repeat(JOIN_MIN)));
        let more = joined(&base, "c");
        assert_ne!(more.as_bytes().as_ptr(), base.as_bytes().as_ptr());
        assert_eq!(base.as_bytes().len(), JOIN_MIN);
    }

    /// A text kept and never read holds its tail, but not all that was
    /// put after it: a tail ends once it doubled the text it began with,
    /// and the next piece starts a new one.
    #[test]
    fn an_old_text_does_not_keep_all_that_came_after_it() {
        // grown without a read, and with the text of each step read
        for read in [false, true] {
            let base = Rc::new(Text::from("a".repeat(JOIN_MIN)));
            let old = Rc::new(joined(&base, "old\n"));
            drop(base);
            let mut last = old.clone();
            for i in 0..20_000 {
                let next = Rc::new(joined(&last, &format!("line {i}\n")));
                if read && i > 0 {
                    assert!(last.as_bytes().ends_with(b"\n"));
                }
                last = next;
            }
            assert!(old.pending());
            assert!(last.byte_len() > 40 * old.byte_len());
            assert!(
                old.kept() <= 4 * old.byte_len(),
                "{} (read: {read})",
                old.kept()
            );
            assert!(last.kept() <= 4 * last.byte_len(), "{}", last.kept());
            assert!(last.as_str().is_some_and(|s| s.ends_with("line 19999\n")));
            assert_eq!(
                old.as_str(),
                Some(&format!("{}old\n", "a".repeat(JOIN_MIN))[..])
            );
        }
    }

    /// `st.text == ""` at every step of a loop does not lay the text out.
    #[test]
    fn a_text_of_another_length_is_unequal_without_a_read() {
        let base = Rc::new(Text::from("a".repeat(JOIN_MIN)));
        let more = joined(&base, "x");
        let (empty, other) = (Text::from(""), Text::from("abc"));
        assert!(more != empty && more != other);
        assert!(more != *base);
        assert!(more != "abc");
        assert!(more.pending());
        assert!(more == Text::from(format!("{}x", "a".repeat(JOIN_MIN))));
        assert!(!more.pending());
    }

    #[test]
    fn a_joined_text_held_alone_grows_in_place() {
        let base = Rc::new(Text::from("a".repeat(JOIN_MIN)));
        let mut more = joined(&base, "x");
        // not laid out: the piece goes on the tail
        assert!(more.append(&Text::from("\u{e9}")));
        assert!(more.pending());
        assert_eq!(more.byte_len(), JOIN_MIN + 3);
        assert!(!more.is_ascii());
        assert_eq!(more.char_len(), JOIN_MIN + 2);
        // laid out: a string of its own
        let want = format!("{}x\u{e9}", "a".repeat(JOIN_MIN));
        assert_eq!(more.as_str(), Some(&want[..]));
        assert!(more.append(&Text::from("z")));
        assert_eq!(more.as_str(), Some(&format!("{want}z")[..]));
        assert_eq!(more.char_len(), JOIN_MIN + 3);
        assert_eq!(base.as_bytes().len(), JOIN_MIN);
        // bytes outside UTF-8 go on the tail too (D195)
        let mut more = joined(&base, "x");
        assert!(more.append(&Text::new(b"\xff".to_vec())));
        assert!(more.pending() && !more.is_utf8());
        assert_eq!(more.byte_len(), JOIN_MIN + 2);
        assert!(more.as_bytes().ends_with(b"ax\xff"));
        assert_eq!(base.as_str(), Some(&"a".repeat(JOIN_MIN)[..]));
    }

    #[test]
    fn a_joined_text_is_cut_compared_and_copied_like_any_other() {
        let front = "\u{d55c}a".repeat(JOIN_MIN);
        let want = format!("{front}tail \u{e9}");
        let plain = Text::from(want.clone());
        let base = Rc::new(Text::from(front));
        let more = Rc::new(joined(&base, "tail \u{e9}"));
        // the same value as the plain text
        assert_eq!(*more, plain);
        assert_eq!(Text::cmp(&more, &plain), Ordering::Equal);
        assert!(*base < *more);
        let hash = |t: &Text| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            t.hash(&mut h);
            h.finish()
        };
        assert_eq!(hash(&more), hash(&plain));
        // a piece of it is a view of its laid-out text
        let n = more.char_len();
        let piece = cut(&more, 10, n);
        assert_eq!(piece.as_str(), Some(&want[20..]));
        assert_eq!(piece.char_len(), n - 10);
        // a copy, and the bytes taken out
        let again = joined(&more, "!");
        let copy = again.clone();
        assert_eq!(copy.as_str(), Some(&format!("{want}!")[..]));
        assert_eq!(copy.char_len(), n + 1);
        assert_eq!(again.into_bytes(), format!("{want}!").into_bytes());
        assert_eq!(Rc::unwrap_or_clone(more).into_bytes(), want.into_bytes());
    }

    #[test]
    fn lookups_in_any_order_agree_with_a_walk_from_the_start() {
        let mixed: String = (0..700)
            .map(|i| ["a", "\u{e9}", "\u{d55c}", "\u{1f600}"][(i + i / 3) % 4])
            .collect();
        let big = Rc::new(Text::from(mixed.clone()));
        let view = cut(&big, 100, 700);
        let bytes = Text::new([mixed.as_bytes(), b"\xff\xfe", mixed.as_bytes()].concat());
        // bytes outside UTF-8 of every kind among the characters (VA84):
        // stray continuation bytes, sequences cut short, a lead byte
        // right before a character
        let pieces: [&[u8]; 10] = [
            b"a",
            "\u{e9}".as_bytes(),
            b"\xff",
            b"\x80",
            b"\xe2\x82",
            "\u{d55c}".as_bytes(),
            b"\xf0\x9f",
            b"\xc3",
            "\u{1f600}".as_bytes(),
            b"\xbf\xbf",
        ];
        let rough: Vec<u8> = (0..900)
            .flat_map(|i| pieces[(i + i / 7) % 10].iter().copied())
            .collect();
        let rough = Text::new(rough);
        assert!(!rough.is_utf8());
        // a text not laid out until the first lookup
        let front = Rc::new(Text::from(mixed.repeat(4)));
        let joined = joined(&front, &mixed);
        assert!(joined.pending());
        for t in [&*big, &*view, &bytes, &joined, &rough] {
            let at = offsets(t);
            let n = at.len() - 1;
            let mut order: Vec<usize> = (0..=n + 2).collect();
            order.extend((0..=n).rev());
            order.extend((0..n).map(|i| i * 389 % n));
            order.extend((0..n).map(|i| if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 }));
            for i in order {
                assert_eq!(t.offset_of(i), at[i.min(n)], "character {i} of {n}");
            }
            // the far jumps back made the marks
            assert!(t.seek.get().is_some_and(|s| s.marks.get().is_some()));
        }
    }
}
