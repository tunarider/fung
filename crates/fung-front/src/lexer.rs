//! The lexer: turns fung source text into tokens. It implements the
//! character-level rules of the grammar: newlines are tokens that the parser
//! interprets, comments are kept aside as trivia for the formatter, and only
//! the first error is reported.

use crate::diag::{Arg, Diag, error};
use crate::source::{FileId, Pos};
use crate::unicode;

mod number;
mod string;

pub use number::DUR_RANGE;
pub(crate) use number::INT_RANGE;

/// Classifies a token.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Eof,
    Newline,

    // Literals and names
    Int,
    Float,
    String,
    RawString,
    Duration,
    Symbol,
    Name,
    Tag,

    // Keywords
    KwFn,
    KwIf,
    KwElse,
    KwThen,
    KwMatch,
    KwWhen,
    KwFor,
    KwIn,
    KwNot,
    KwAnd,
    KwOr,
    KwReturn,
    KwImport,
    KwAs,
    KwType,
    KwTest,
    KwAssert,
    KwTrue,
    KwFalse,
    KwNil,

    // Punctuation and operators
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Semi,
    DoubleSemi,
    Dot,
    DotDot,
    DotDotEq,
    Ellipsis,
    FatArrow,
    Arrow,
    Assign,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    SlashSlash,
    Percent,
    Pipe,
    Bar,
    /// `~`: the default for nil (D185).
    Tilde,
    /// `~!`: the default for an `Err`.
    TildeBang,
    Question,
    Bang,
}

const KEYWORDS: [(&str, Kind); 20] = [
    ("fn", Kind::KwFn),
    ("if", Kind::KwIf),
    ("else", Kind::KwElse),
    ("then", Kind::KwThen),
    ("match", Kind::KwMatch),
    ("when", Kind::KwWhen),
    ("for", Kind::KwFor),
    ("in", Kind::KwIn),
    ("not", Kind::KwNot),
    ("and", Kind::KwAnd),
    ("or", Kind::KwOr),
    ("return", Kind::KwReturn),
    ("import", Kind::KwImport),
    ("as", Kind::KwAs),
    ("type", Kind::KwType),
    ("test", Kind::KwTest),
    ("assert", Kind::KwAssert),
    ("true", Kind::KwTrue),
    ("false", Kind::KwFalse),
    ("nil", Kind::KwNil),
];

impl Kind {
    /// Reports a reserved word. Where only a name can appear (after `.`, as a
    /// map key) the parser accepts keywords as plain names.
    pub fn is_keyword(self) -> bool {
        // the table, not the order of the enum's variants (FE62)
        KEYWORDS.iter().any(|&(_, k)| k == self)
    }

    /// The reserved words and their kinds.
    pub fn keywords() -> &'static [(&'static str, Kind)] {
        &KEYWORDS
    }

    /// A token that may start a line continuing the statement before it
    /// (01: 줄 이어짐 규칙 2): it cannot start a statement. The parser
    /// and the formatter read this one list (FE22).
    pub fn starts_continuation(self) -> bool {
        use Kind::*;
        matches!(
            self,
            Pipe | Dot | Tilde | TildeBang | KwAnd | KwOr | KwThen | KwElse
        )
    }

    /// A line-final token after which the statement goes on (01: 줄
    /// 이어짐 규칙 1), brackets, `,` and block colons aside, which the
    /// formatter indents through its opener stack. The formatter's list;
    /// a parser test holds the parser to it (FE22).
    pub fn ends_open(self) -> bool {
        use Kind::*;
        matches!(
            self,
            Plus | Minus
                | Star
                | Slash
                | SlashSlash
                | Percent
                | StarStar
                | Eq
                | Ne
                | Lt
                | Gt
                | Le
                | Ge
                | KwIn
                | Tilde
                | TildeBang
                | Pipe
                | DotDot
                | DotDotEq
                | KwAnd
                | KwOr
                | KwNot
                | Assign
                | FatArrow
                | Arrow
                | Dot
                | KwThen
                | KwElse
                | Bar
        )
    }

    /// How the kind reads in an error message.
    pub fn describe(self) -> &'static str {
        use Kind::*;
        match self {
            Eof => "end of file",
            Newline => "newline",
            Int => "integer",
            Float => "float",
            String => "string",
            RawString => "raw string",
            Duration => "duration",
            Symbol => "symbol",
            Name => "name",
            Tag => "tag",
            KwFn => "fn",
            KwIf => "if",
            KwElse => "else",
            KwThen => "then",
            KwMatch => "match",
            KwWhen => "when",
            KwFor => "for",
            KwIn => "in",
            KwNot => "not",
            KwAnd => "and",
            KwOr => "or",
            KwReturn => "return",
            KwImport => "import",
            KwAs => "as",
            KwType => "type",
            KwTest => "test",
            KwAssert => "assert",
            KwTrue => "true",
            KwFalse => "false",
            KwNil => "nil",
            LParen => "(",
            RParen => ")",
            LBracket => "[",
            RBracket => "]",
            LBrace => "{",
            RBrace => "}",
            Comma => ",",
            Colon => ":",
            Semi => ";",
            DoubleSemi => ";;",
            Dot => ".",
            DotDot => "..",
            DotDotEq => "..=",
            Ellipsis => "...",
            FatArrow => "=>",
            Arrow => "->",
            Assign => "=",
            Eq => "==",
            Ne => "!=",
            Lt => "<",
            Gt => ">",
            Le => "<=",
            Ge => ">=",
            Plus => "+",
            Minus => "-",
            Star => "*",
            StarStar => "**",
            Slash => "/",
            SlashSlash => "//",
            Percent => "%",
            Pipe => "|>",
            Bar => "|",
            Tilde => "~",
            TildeBang => "~!",
            Question => "?",
            Bang => "!",
        }
    }
}

/// One piece of a `"..."` string: literal text, or the code of an
/// interpolated `${...}` expression, lexed with the string (its tokens,
/// ending in an `Eof` at the closing brace) for the parser to parse.
#[derive(Clone, Debug)]
pub struct Part {
    pub is_code: bool,
    /// A literal part's text (empty for code).
    pub text: String,
    /// Literal text that is not valid UTF-8 (`\xff`, L4); `text` is
    /// then empty.
    pub bytes: Option<Vec<u8>>,
    pub pos: Pos,
    /// Byte offsets of the code in the whole source: from just after `${`
    /// to its closing `}` (`lex_at` adds `base`).
    pub off: usize,
    pub end: usize,
    /// A code part's tokens. The code is lexed once, with its string: a
    /// nested interpolation is not lexed again per level (FE16).
    pub toks: Vec<Token>,
}

/// One lexical unit. `text` is the source slice (for names, tags and symbols
/// it is the identifier without any sigil). `int`, `float`, `dur` (nanoseconds)
/// and `parts` carry the decoded value of literals.
#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    pub pos: Pos,
    /// Byte offset of the token's first byte in the source.
    pub off: usize,
    /// Byte offset just past the token.
    pub end: usize,
    pub int: i64,
    pub float: f64,
    pub dur: i64,
    pub parts: Vec<Part>,
    /// A name as written, when its NFC form (`text`) differs: error
    /// underlines count the letters written.
    pub raw: Option<String>,
}

impl Token {
    /// Whether this is a string token, `"..."` or `` `...` ``: where a
    /// string without interpolation is written, both are the same (D129).
    pub fn is_string(&self) -> bool {
        matches!(self.kind, Kind::String | Kind::RawString)
    }

    /// The value of a `"..."` or `` `...` `` token with no interpolation:
    /// its text, or its bytes when they are not UTF-8 (L4). `None` when it
    /// interpolates (a raw string never does).
    pub fn plain(&self) -> Option<Result<String, Vec<u8>>> {
        if self.kind == Kind::RawString {
            return Some(Ok(self.text.clone()));
        }
        let mut bytes = Vec::new();
        for part in &self.parts {
            if part.is_code {
                return None;
            }
            bytes.extend_from_slice(part.bytes());
        }
        Some(String::from_utf8(bytes).map_err(|e| e.into_bytes()))
    }
}

impl Part {
    /// A literal part's bytes.
    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_deref().unwrap_or(self.text.as_bytes())
    }
}

/// Trivia kept aside for the formatter.
#[derive(Clone, Debug)]
pub struct Comment {
    pub pos: Pos,
    pub text: String,
    /// Byte offset of the `#` in the source (the formatter maps it back
    /// to the source bytes).
    pub off: usize,
}

/// Lexes source text into tokens. The last token is always `Eof`. Only the
/// first error is reported. A leading byte order mark (U+FEFF) is skipped and
/// does not count as a column.
pub fn lex(file: FileId, src: &str) -> Result<(Vec<Token>, Vec<Comment>), Diag> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    lex_at(
        file,
        src,
        Pos {
            file,
            line: 1,
            col: 1,
        },
        0,
    )
}

/// Lexes text that sits inside a larger file, such as the code of a `${...}`
/// interpolation, so that positions refer to the enclosing file.
pub fn lex_at(
    file: FileId,
    src: &str,
    start: Pos,
    base: usize,
) -> Result<(Vec<Token>, Vec<Comment>), Diag> {
    let mut lx = Lexer {
        file,
        src,
        off: 0,
        start: 0,
        base,
        line: start.line,
        col: start.col,
        toks: Vec::new(),
        comments: Vec::new(),
        interp_depth: 0,
    };
    lx.run()?;
    Ok((lx.toks, lx.comments))
}

struct Lexer<'a> {
    file: FileId,
    src: &'a str,
    /// Byte offset of the next char.
    off: usize,
    /// Byte offset where the token being lexed began.
    start: usize,
    /// Offset of `src` inside the whole file, added to spans.
    base: usize,
    line: u32,
    /// Char column of the next char, 1-based.
    col: u32,
    toks: Vec<Token>,
    comments: Vec<Comment>,
    /// How many `${…}` the lexer is inside, bounded by the parser's
    /// `MAX_DEPTH` (E0115).
    interp_depth: usize,
}

fn is_digit(c: Option<char>) -> bool {
    matches!(c, Some('0'..='9'))
}

fn is_ident_start(c: Option<char>) -> bool {
    c.is_some_and(unicode::starts_word)
}

fn is_ident_part(c: Option<char>) -> bool {
    c.is_some_and(unicode::continues_word)
}

/// The kind of a word (NFC) the lexer reads as one identifier: a
/// reserved word, a tag (uppercase first letter), or a name; `None` for an
/// empty word.
fn word_kind(text: &str) -> Option<Kind> {
    let first = text.chars().next()?;
    Some(
        if let Some((_, k)) = KEYWORDS.iter().find(|(w, _)| *w == text) {
            *k
        } else if unicode::is_upper(first) {
            Kind::Tag
        } else {
            Kind::Name
        },
    )
}

/// Whether `s` (NFC) is a name a value can be bound to and read by (01):
/// one name token, not a reserved word, not a tag, and not `_`, which
/// binds nothing (FE95). The loader checks names from file names with it
/// (FE30).
pub fn is_name(s: &str) -> bool {
    s != "_" && unicode::is_word(s) && word_kind(s) == Some(Kind::Name)
}

/// A hexadecimal digit, in either case: in a number literal and in an
/// escape alike (D127).
fn is_hex_digit(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_hexdigit())
}

/// The bidirectional embedding, override and isolate controls (U+202A–
/// U+202E, U+2066–U+2069): in a comment or a string they make text show
/// in another order than it reads ("Trojan Source", D59).
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

impl<'a> Lexer<'a> {
    fn pos(&self) -> Pos {
        Pos {
            file: self.file,
            line: self.line,
            col: self.col,
        }
    }

    fn err(&self, code: &str, pos: Pos, arg: &str) -> Diag {
        error(code, pos, vec![Arg::Str(arg.to_string())])
    }

    /// The next char without consuming it, or `None` at end of input.
    fn peek(&self) -> Option<char> {
        self.peek_at(0)
    }

    /// The n-th char ahead (0 = next), or `None` past the end.
    fn peek_at(&self, n: usize) -> Option<char> {
        self.src[self.off..].chars().nth(n)
    }

    /// Consumes one char. At end of input it returns U+FFFD (no char) and
    /// still bumps the column.
    fn advance(&mut self) -> char {
        let Some(c) = self.src[self.off..].chars().next() else {
            self.col += 1;
            return '\u{fffd}';
        };
        self.off += c.len_utf8();
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        c
    }

    fn token(&self, kind: Kind, text: &str, pos: Pos) -> Token {
        Token {
            kind,
            text: text.to_string(),
            pos,
            off: self.base + self.start,
            end: self.base + self.off,
            int: 0,
            float: 0.0,
            dur: 0,
            parts: Vec::new(),
            raw: None,
        }
    }

    fn emit(&mut self, kind: Kind, text: &str, pos: Pos) -> &mut Token {
        let t = self.token(kind, text, pos);
        self.toks.push(t);
        self.toks.last_mut().expect("just pushed")
    }

    fn run(&mut self) -> Result<(), Diag> {
        loop {
            if self.peek().is_none() {
                self.start = self.off;
                let p = self.pos();
                self.emit(Kind::Eof, "", p);
                return Ok(());
            }
            self.step()?;
        }
    }

    /// Lexes what starts at the next char (not the end): one token, or
    /// blanks, a newline, a comment.
    pub(super) fn step(&mut self) -> Result<(), Diag> {
        let c = self.peek();
        self.start = self.off;
        match c {
            None => unreachable!("step at the end of input"),
            Some('\r') if self.peek_at(1) == Some('\n') => {
                // Windows line ending: one newline token at the \r.
                let p = self.pos();
                self.advance();
                self.advance();
                self.emit(Kind::Newline, "\n", p);
            }
            Some(' ' | '\t') => {
                self.advance();
            }
            Some('\n') => {
                let p = self.pos();
                self.advance();
                self.emit(Kind::Newline, "\n", p);
            }
            Some('#') => self.comment()?,
            c if is_digit(c) => self.number()?,
            Some('"') => self.str()?,
            Some('`') => self.raw_str()?,
            Some('\'') => self.symbol()?,
            c if is_ident_start(c) => self.ident(),
            _ => self.punct()?,
        }
        Ok(())
    }

    /// A comment runs to the end of the line: `\n` or `\r\n`. A carriage
    /// return alone is not a line end, and not a character a comment may
    /// hold either: a terminal would show the code after it over the
    /// comment (FE13).
    fn comment(&mut self) -> Result<(), Diag> {
        let p = self.pos();
        let start = self.off;
        loop {
            match self.peek() {
                None | Some('\n') => break,
                Some('\r') if self.peek_at(1) == Some('\n') => break,
                Some('\r') => return Err(self.err("E0101", self.pos(), "\r")),
                Some(c) if is_bidi_control(c) => return Err(self.bidi_error()),
                Some(_) => {
                    self.advance();
                }
            }
        }
        self.comments.push(Comment {
            pos: p,
            text: self.src[start..self.off].to_string(),
            off: self.base + start,
        });
        Ok(())
    }

    fn ident(&mut self) {
        let p = self.pos();
        let start = self.off;
        let first = self.advance();
        while is_ident_part(self.peek()) {
            self.advance();
        }
        // A name's text is its NFC form (01), a map key's too (D130); the
        // source keeps its bytes, and the token the written form for
        // error underlines.
        let written = &self.src[start..self.off];
        let text = unicode::nfc(written).into_owned();
        let raw = (text != written).then(|| written.to_string());
        let kind = word_kind(&text).unwrap_or(if unicode::is_upper(first) {
            Kind::Tag
        } else {
            Kind::Name
        });
        self.emit(kind, &text, p).raw = raw;
    }

    /// Tries the longest operator first so that `..=` wins over `..` and `;;`
    /// over `;` (the lexer always cuts `;;` as long as it can).
    /// Operators are ASCII, so they are compared as prefixes of the rest
    /// of the source, with no copy (FE39).
    fn punct(&mut self) -> Result<(), Diag> {
        let p = self.pos();
        let src = self.src;
        let rest = &src[self.off..];
        let prefix = |n: usize| rest.get(..n);
        let (kind, len) = if let Some(k) = prefix(3).and_then(punct3) {
            (k, 3)
        } else if let Some(k) = prefix(2).and_then(punct2) {
            (k, 2)
        } else if let Some(k) = prefix(1).and_then(punct1) {
            (k, 1)
        } else {
            let one: String = rest.chars().take(1).collect();
            let d = self.err("E0101", p, &one);
            // `&&` of another language (FE43)
            if let Some(h) = prefix(2).and_then(crate::habits::operator) {
                return Err(d.span(2).with_help(h));
            }
            return Err(d);
        };
        for _ in 0..len {
            self.advance();
        }
        self.emit(kind, &rest[..len], p);
        Ok(())
    }
}

fn punct3(s: &str) -> Option<Kind> {
    match s {
        "..=" => Some(Kind::DotDotEq),
        "..." => Some(Kind::Ellipsis),
        _ => None,
    }
}

fn punct2(s: &str) -> Option<Kind> {
    use Kind::*;
    Some(match s {
        "==" => Eq,
        "!=" => Ne,
        "<=" => Le,
        ">=" => Ge,
        "=>" => FatArrow,
        "->" => Arrow,
        "//" => SlashSlash,
        "**" => StarStar,
        "|>" => Pipe,
        "~!" => TildeBang,
        ".." => DotDot,
        ";;" => DoubleSemi,
        _ => return None,
    })
}

fn punct1(s: &str) -> Option<Kind> {
    use Kind::*;
    Some(match s {
        "(" => LParen,
        ")" => RParen,
        "[" => LBracket,
        "]" => RBracket,
        "{" => LBrace,
        "}" => RBrace,
        "," => Comma,
        ":" => Colon,
        ";" => Semi,
        "." => Dot,
        "=" => Assign,
        "<" => Lt,
        ">" => Gt,
        "+" => Plus,
        "-" => Minus,
        "*" => Star,
        "/" => Slash,
        "%" => Percent,
        "!" => Bang,
        "?" => Question,
        "~" => Tilde,
        "|" => Bar,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::SourceMap;

    pub(super) fn lex_src(src: &str) -> Result<(Vec<Token>, Vec<Comment>), Diag> {
        let mut sm = SourceMap::new();
        let f = sm.add("t.fung", src);
        lex(f, src)
    }

    fn kinds(src: &str) -> Vec<Kind> {
        let (toks, _) = lex_src(src).expect("lex");
        toks[..toks.len() - 1].iter().map(|t| t.kind).collect()
    }

    fn p(line: u32, col: u32) -> (u32, u32) {
        (line, col)
    }

    #[test]
    fn punctuation_longest_match() {
        use Kind::*;
        assert_eq!(
            kinds(";; ;;; ;;;;"),
            vec![DoubleSemi, DoubleSemi, Semi, DoubleSemi, DoubleSemi]
        );
        assert_eq!(kinds(". .. ..= ..."), vec![Dot, DotDot, DotDotEq, Ellipsis]);
        assert_eq!(kinds("a;;b"), vec![Name, DoubleSemi, Name]);
        assert_eq!(
            kinds("( ) [ ] { } , : ;"),
            vec![
                LParen, RParen, LBracket, RBracket, LBrace, RBrace, Comma, Colon, Semi
            ]
        );
        assert_eq!(
            kinds("= == => -> - <= < >= > !="),
            vec![Assign, Eq, FatArrow, Arrow, Minus, Le, Lt, Ge, Gt, Ne]
        );
        assert_eq!(
            kinds("+ * ** / // % |> | ~ ~! ? !"),
            vec![
                Plus, Star, StarStar, Slash, SlashSlash, Percent, Pipe, Bar, Tilde, TildeBang,
                Question, Bang
            ]
        );
    }

    /// The two defaults are `~` and `~!` (D185). No binary operator
    /// starts with a postfix one, so a postfix `!` or `?` written against
    /// a default reads the same with and without spaces; two `?` are two
    /// postfix operators.
    #[test]
    fn defaults_and_postfix_operators_do_not_join() {
        use Kind::*;
        assert_eq!(kinds("a~b"), vec![Name, Tilde, Name]);
        assert_eq!(kinds("a~!b"), vec![Name, TildeBang, Name]);
        assert_eq!(kinds("r!~5"), kinds("r! ~ 5"));
        assert_eq!(kinds("r!~5"), vec![Name, Bang, Tilde, Int]);
        assert_eq!(kinds("r?~!5"), vec![Name, Question, TildeBang, Int]);
        assert_eq!(kinds("r!~!5"), vec![Name, Bang, TildeBang, Int]);
        assert_eq!(kinds("r??"), vec![Name, Question, Question]);
        assert_eq!(kinds("a ?? b"), vec![Name, Question, Question, Name]);
    }

    /// A digit its base does not have is a malformed number, not one out
    /// of range (FE71).
    #[test]
    fn a_digit_outside_the_base_is_malformed() {
        for src in ["0b12", "0o89", "0b1f"] {
            assert_eq!(lex_src(src).unwrap_err().code, "E0102", "{src}");
        }
        assert_eq!(lex_src("0xffffffffffffffffff").unwrap_err().code, "E0135");
    }

    /// A character that shows nothing is not part of a name (D102): two
    /// names that look the same would be different variables.
    #[test]
    fn invisible_characters_are_not_part_of_a_name() {
        for c in [
            '\u{200c}',
            '\u{200d}',
            '\u{034f}',
            '\u{fe0f}',
            '\u{e0100}',
            '\u{180b}',
            '\u{3164}',
        ] {
            let d = lex_src(&format!("a{c} = 1")).unwrap_err();
            assert_eq!((d.code.as_str(), d.pos.col), ("E0101", 2), "{c:?}");
            let d = lex_src(&format!("x = 'a{c}")).unwrap_err();
            assert_eq!(d.code, "E0101", "{c:?}");
        }
        // A combining mark shows: it stays part of the name.
        assert!(lex_src("cafe\u{301} = 1").is_ok());
    }

    #[test]
    fn identifiers_keywords_and_tags() {
        use Kind::*;
        let (toks, _) = lex_src("fn is_log Ok _x 파일목록 Red true nil x1").unwrap();
        let want = [
            (KwFn, "fn"),
            (Name, "is_log"),
            (Tag, "Ok"),
            (Name, "_x"),
            (Name, "파일목록"),
            (Tag, "Red"),
            (KwTrue, "true"),
            (KwNil, "nil"),
            (Name, "x1"),
        ];
        for (i, (k, text)) in want.iter().enumerate() {
            assert_eq!(
                (toks[i].kind, toks[i].text.as_str()),
                (*k, *text),
                "token {i}"
            );
        }
    }

    #[test]
    fn all_keywords_are_recognized() {
        for (word, kind) in Kind::keywords() {
            let (toks, _) = lex_src(word).unwrap();
            assert_eq!(toks[0].kind, *kind, "{word}");
            assert!(kind.is_keyword());
        }
        assert_eq!(Kind::keywords().len(), 20, "01. reserved words");
        assert!(!Kind::Name.is_keyword());
        assert!(!Kind::Bang.is_keyword());
        assert_eq!(Kind::Eof.describe(), "end of file");
        assert_eq!(Kind::KwFn.describe(), "fn");
        assert_eq!(Kind::Bang.describe(), "!");
    }

    #[test]
    fn newlines_comments_and_positions() {
        use Kind::*;
        let src = "a # first\r\n  b\n\n# only comment\nc";
        let (toks, comments) = lex_src(src).unwrap();
        let want = [Name, Newline, Name, Newline, Newline, Newline, Name, Eof];
        let got: Vec<Kind> = toks.iter().map(|t| t.kind).collect();
        assert_eq!(got, want);
        let want_pos = [p(1, 1), p(1, 10), p(2, 3)];
        for (i, w) in want_pos.iter().enumerate() {
            assert_eq!((toks[i].pos.line, toks[i].pos.col), *w, "token {i}");
        }
        assert_eq!(comments.len(), 2);
        assert_eq!(comments[0].text, "# first");
        assert_eq!(comments[1].text, "# only comment");
        assert_eq!((comments[1].pos.line, comments[1].pos.col), (4, 1));
    }

    /// A carriage return is only a newline in `\r\n`; alone, outside a
    /// string, it is an unexpected character, also in a comment, so a
    /// terminal and an editor cannot show code the lexer reads otherwise
    /// (FE13).
    #[test]
    fn lone_carriage_return_is_e0101() {
        for (src, col) in [("x = 1\ry = 2", 6), ("# hello\rprint(1)", 8), ("x\r", 2)] {
            let d = lex_src(src).unwrap_err();
            assert_eq!((d.code.as_str(), d.pos.col), ("E0101", col), "{src:?}");
            assert_eq!(d.args, vec![Arg::Str("\r".to_string())], "{src:?}");
        }
        // inside string literals it is a character like any other
        let (toks, _) = lex_src("x = `a\rb` + \"c\rd\"").unwrap();
        assert_eq!(toks[2].text, "a\rb");
        let (_, comments) = lex_src("# a\r\nx").unwrap();
        assert_eq!(comments[0].text, "# a");
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let (toks, _) = lex_src("참치 x").unwrap();
        assert_eq!(toks[1].pos.col, 4);
    }

    #[test]
    fn columns_count_chars_and_bom_is_skipped() {
        let src = "\u{feff}x = \"한글\" y";
        let (toks, _) = lex_src(src).unwrap();
        assert_eq!((toks[0].pos.line, toks[0].pos.col), (1, 1));
        assert_eq!(toks[3].pos.col, 10); // y comes after a 2-char string
    }

    #[test]
    fn unknown_escape_is_e0103() {
        let d = lex_src("\tx = \"\\q\"").unwrap_err();
        assert_eq!((d.code.as_str(), d.pos.col), ("E0103", 7));
        assert_eq!(d.args, vec![Arg::Str("`\\q`".to_string())]);
    }

    #[test]
    fn unexpected_character() {
        let d = lex_src("a @ b").unwrap_err();
        assert_eq!(d.code, "E0101");
        assert_eq!((d.pos.line, d.pos.col), (1, 3));
        assert_eq!(d.args, vec![Arg::Str("@".to_string())]);
    }

    #[test]
    fn empty_source_is_just_eof() {
        let (toks, _) = lex_src("").unwrap();
        assert_eq!(toks.len(), 1);
        assert_eq!(toks[0].kind, Kind::Eof);
    }

    #[test]
    fn nul_byte_is_rejected_not_treated_as_eof() {
        let d = lex_src("x\x00y").unwrap_err();
        assert_eq!((d.code.as_str(), d.pos.col), ("E0101", 2));
        assert!(lex_src("print(1)\n\x00print(2)").is_err());
    }

    #[test]
    fn leading_bom_is_skipped() {
        let (toks, _) = lex_src("\u{feff}x").unwrap();
        assert_eq!(toks[0].kind, Kind::Name);
        assert_eq!(toks[0].text, "x");
        assert_eq!(toks[0].pos.col, 1);
        // Only a leading BOM is special; elsewhere it is an unexpected character.
        let d = lex_src("x\u{feff}").unwrap_err();
        assert_eq!(d.code, "E0101");
    }

    #[test]
    fn lex_at_starts_from_given_position() {
        let mut sm = SourceMap::new();
        let f = sm.add("t.fung", "x + 1");
        let start = Pos {
            file: f,
            line: 3,
            col: 10,
        };
        let (toks, _) = lex_at(f, "x + 1", start, 0).unwrap();
        assert_eq!((toks[0].pos.line, toks[0].pos.col), (3, 10));
        assert_eq!(toks[2].pos.col, 14);
    }

    #[test]
    fn lex_at_adds_base_to_spans() {
        let mut sm = SourceMap::new();
        let f = sm.add("t.fung", "x");
        let start = Pos {
            file: f,
            line: 1,
            col: 1,
        };
        let (toks, _) = lex_at(f, "ab", start, 100).unwrap();
        assert_eq!((toks[0].off, toks[0].end), (100, 102));
    }

    #[test]
    fn tokens_carry_byte_spans() {
        let src = "참치 = \"a b\" + 1 `raw` 'sym 1.5 2h";
        let (toks, _) = lex_src(src).unwrap();
        let want = [
            "참치", "=", "\"a b\"", "+", "1", "`raw`", "'sym", "1.5", "2h",
        ];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(&src[toks[i].off..toks[i].end], *w, "token {i}");
        }
        let eof = toks.last().unwrap();
        assert_eq!((eof.off, eof.end), (src.len(), src.len()));
    }

    /// A decimal number of two or more digits starting with 0 is E0102
    /// (FE1): `0755` would read as 755, not the octal the shell means.
    #[test]
    fn leading_zero_is_e0102() {
        for src in ["0755", "007", "00", "0_1", "x = 0644"] {
            let d = lex_src(src).unwrap_err();
            assert_eq!(d.code, "E0102", "{src}");
            let help = d.help.unwrap_or_default();
            assert!(help.contains("0o"), "{src}: {help}");
        }
        // A float or a duration has no octal form: the help only says to
        // drop the zeros.
        for src in ["01.5", "05s", "01e3", "x = 00.25"] {
            let d = lex_src(src).unwrap_err();
            assert_eq!(d.code, "E0102", "{src}");
            let help = d.help.unwrap_or_default();
            assert!(
                !help.contains("0o") && help.contains("drop the leading zero"),
                "{src}: {help}"
            );
        }
        for src in [
            "0", "0.5", "0s", "0ms", "0e3", "0x1f", "0o755", "0b10", "10", "100s",
        ] {
            assert!(lex_src(src).is_ok(), "{src}");
        }
    }
}
