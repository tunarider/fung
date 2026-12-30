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
    Bytes(Vec<u8>),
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
    Yes,
    /// The tail has grown past the text already: another text was grown
    /// from it.
    Forked,
    /// The tail holds twice what it began with.
    Full,
}

struct Pieces {
    /// Valid UTF-8 and never `Joined`. Laying a text out moves its bytes
    /// here (`Tail::lay_out`), so the next text laid out adds only what
    /// came after: a loop that reads the text of each step stays linear.
    front: Rc<Text>,
    /// The pieces after the front, from byte `done` on: the bytes before
    /// it are in the front already, and are cut off once they are half
    /// of the buffer.
    more: String,
    done: usize,
    /// The bytes of the front when the tail was made.
    born: usize,
}

impl Pieces {
    /// The bytes of the front and the pieces.
    fn len(&self) -> usize {
        self.front.byte_len() + self.more.len() - self.done
    }

    /// Moves the next `n` bytes of the pieces into the front: into the
    /// front's own buffer when nothing else holds it, a copy otherwise.
    fn settle(&mut self, n: usize) {
        let piece = &self.more[self.done..self.done + n];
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
        self.done += n;
        if self.done * 2 >= self.more.len() {
            self.more.drain(..self.done);
            self.done = 0;
        }
    }
}

impl Tail {
    fn after(front: Rc<Text>, piece: &str) -> Rc<Tail> {
        let born = front.byte_len();
        Rc::new(Tail(RefCell::new(Pieces {
            front,
            more: piece.to_string(),
            done: 0,
            born,
        })))
    }

    /// Puts `piece` after a text of `len` bytes, when that text is the
    /// end of the tail and the tail is not full.
    fn push(&self, len: usize, piece: &str) -> Pushed {
        let mut pieces = self.0.borrow_mut();
        if pieces.len() != len {
            return Pushed::Forked;
        }
        if len >= 2 * pieces.born {
            return Pushed::Full;
        }
        pieces.more.push_str(piece);
        Pushed::Yes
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
    /// Of a string that is not UTF-8: the offsets of its first and last
    /// bytes outside UTF-8, found the first time a big piece is cut from
    /// it (VA72).
    bad: OnceCell<(usize, usize)>,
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
            chars: Cell::new(UNCOUNTED),
            seek: OnceCell::new(),
        }
    }

    pub fn new(bytes: Vec<u8>) -> Text {
        match String::from_utf8(bytes) {
            Ok(s) => Text::from(s),
            Err(e) => Text::with(Repr::Bytes(e.into_bytes()), NOT_ASCII),
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        match &self.repr {
            Repr::Utf8(s) => s.as_bytes(),
            Repr::Bytes(b) => b,
            Repr::View { root, lo, hi } => &root.as_bytes()[*lo..*hi],
            Repr::Joined(j) => self.laid_out(j).as_bytes(),
        }
    }

    /// The number of bytes, without laying a joined text out.
    pub fn byte_len(&self) -> usize {
        match &self.repr {
            Repr::Utf8(s) => s.len(),
            Repr::Bytes(b) => b.len(),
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
            Repr::Bytes(b) => b,
            Repr::View { root, lo, hi } => root.as_bytes()[lo..hi].to_vec(),
            Repr::Joined(_) => unreachable!("laid out above"),
        }
    }

    /// The text, when it is valid UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        match &self.repr {
            Repr::Utf8(s) => Some(s),
            Repr::Bytes(_) => None,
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
            Repr::Bytes(_) => false,
            Repr::View { root, .. } => root.is_utf8(),
            Repr::Joined(_) => true,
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
            Repr::Utf8(_) | Repr::Bytes(_) => (this, 0),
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
        let seek = self.seek.get_or_init(Box::default);
        let (first, last) = *seek.bad.get_or_init(|| {
            let (mut at, mut first, mut last) = (0, None, 0);
            for chunk in self.as_bytes().utf8_chunks() {
                at += chunk.valid().len();
                if !chunk.invalid().is_empty() {
                    first.get_or_insert(at);
                    at += chunk.invalid().len();
                    last = at - 1;
                }
            }
            (first.expect("not UTF-8"), last)
        });
        (lo..hi).contains(&first) || (lo..hi).contains(&last)
    }

    /// `x` followed by `y`. Two valid UTF-8 texts are joined as text, with
    /// no check of the result, and their counted characters add up (VA26,
    /// VA32); otherwise the bytes are looked at again (bytes outside UTF-8
    /// may join into characters at the seam).
    pub fn concat(x: &Text, y: &Text) -> Text {
        if let (Some(a), Some(b)) = (x.as_str(), y.as_str()) {
            let mut s = String::with_capacity(a.len() + b.len());
            s.push_str(a);
            s.push_str(b);
            let t = Text::ascii(s, x.is_ascii() && y.is_ascii());
            if let (Some(m), Some(n)) = (x.counted(), y.counted()) {
                t.chars.set(m + n);
            }
            return t;
        }
        let mut b = Vec::with_capacity(x.as_bytes().len() + y.as_bytes().len());
        b.extend_from_slice(x.as_bytes());
        b.extend_from_slice(y.as_bytes());
        Text::new(b)
    }

    /// `this` followed by `y` with nothing copied but `y` (D192): for a
    /// long text another value holds, so `st.text + piece` in a loop that
    /// keeps `st` costs the pieces. `None` when the two are copied
    /// instead: a short text, bytes outside UTF-8, or a text another text
    /// was grown from already.
    pub fn join(this: &Rc<Text>, y: &Text) -> Option<Text> {
        let piece = y.as_str()?;
        let tail = match &this.repr {
            Repr::Joined(j) => match j.flat.get() {
                Some(flat) => Tail::after(flat.clone(), piece),
                None => {
                    let tail = j.tail().expect("a text not laid out has its tail");
                    match tail.push(j.len, piece) {
                        Pushed::Yes => tail,
                        Pushed::Forked => return None,
                        Pushed::Full => Tail::after(this.laid_out(j).clone(), piece),
                    }
                }
            },
            _ if this.byte_len() < JOIN_MIN || !this.is_utf8() => return None,
            _ => Tail::after(this.clone(), piece),
        };
        let joined = Joined {
            tail: Cell::new(Some(tail)),
            len: this.byte_len() + piece.len(),
            flat: OnceCell::new(),
        };
        let t = Text::with(Repr::Joined(joined), this.ascii_with(y));
        t.chars.set(this.counted_with(y));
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

    /// The characters of this text followed by `y`, when both are counted.
    fn counted_with(&self, y: &Text) -> usize {
        match (self.counted(), y.counted()) {
            (Some(m), Some(n)) => m + n,
            _ => UNCOUNTED,
        }
    }

    /// Puts `y` after this text in place, when both are valid UTF-8 (a
    /// string held by one value only grows, `s = s + x`, VA32); false
    /// otherwise, and nothing changed. A view becomes a string of its own
    /// first. A joined text puts `y` on its tail, or grows the text it
    /// was laid out to; false when another text holds either.
    pub fn append(&mut self, y: &Text) -> bool {
        let Some(piece) = y.as_str() else {
            return false;
        };
        let (ascii, counted) = (self.ascii_with(y), self.counted_with(y));
        if !self.grow(piece) {
            return false;
        }
        self.ascii.set(ascii);
        self.chars.set(counted);
        true
    }

    /// `append` of the bytes alone: what is known of the characters is
    /// the caller's to set.
    fn grow(&mut self, piece: &str) -> bool {
        if let Repr::Joined(j) = &mut self.repr
            && j.flat.get().is_none()
        {
            let tail = j.tail.get_mut().as_ref();
            let tail = tail.expect("a text not laid out has its tail");
            match tail.push(j.len, piece) {
                Pushed::Yes => {
                    j.len += piece.len();
                    return true;
                }
                Pushed::Forked => return false,
                Pushed::Full => {}
            }
        }
        // A joined text becomes the string it is laid out to, when no
        // other value holds that.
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
        if let Repr::View { .. } = self.repr {
            let Some(own) = self.as_str() else {
                return false;
            };
            self.repr = Repr::Utf8(own.to_string());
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
            Repr::Bytes(b) => b.capacity(),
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
    fn a_short_text_and_bytes_outside_utf8_are_copied() {
        let short = Rc::new(Text::from("a".repeat(JOIN_MIN - 1)));
        assert!(Text::join(&short, &Text::from("x")).is_none());
        let long = Rc::new(Text::from("a".repeat(JOIN_MIN)));
        assert!(Text::join(&long, &Text::new(b"\xff".to_vec())).is_none());
        let bytes = Rc::new(Text::new([b"\xff".as_slice(), &[b'a'; JOIN_MIN]].concat()));
        assert!(Text::join(&bytes, &Text::from("x")).is_none());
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
        // bytes outside UTF-8 are never put on a tail
        let mut more = joined(&base, "x");
        assert!(!more.append(&Text::new(b"\xff".to_vec())));
        assert_eq!(more.byte_len(), JOIN_MIN + 1);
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
