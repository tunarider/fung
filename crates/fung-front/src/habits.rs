//! Habits from other languages that fung recognizes at an error (FE43):
//! one table of words and one of tokens, each with the help that says how
//! fung writes it. The lexer, the parser and the resolver consult it only
//! once they have an error; nothing here changes what parses.

/// A word other languages use as a keyword where fung has none.
pub struct Word {
    pub words: &'static [&'static str],
    pub help: &'static str,
    /// A value word (`null`): looked up when the resolver finds the name
    /// undefined, as well as at the start of a statement.
    pub value: bool,
}

pub const WORDS: &[Word] = &[
    Word {
        words: &["elif", "elsif", "elseif"],
        help: "fung writes `else if`",
        value: false,
    },
    Word {
        words: &["while", "loop"],
        help: "fung has no loop on a condition: walk a collection with `for x in xs:`, or repeat with recursion, `until(x, f, pred)` or `iterate(x, f, n)`",
        value: false,
    },
    Word {
        words: &["let", "var", "const", "val"],
        help: "a name is bound without a keyword: `x = 1`",
        value: false,
    },
    Word {
        words: &["def", "function", "func", "fun"],
        help: "a function is defined with `fn`: `fn name(x): … ;;` or `fn name(x) = …`",
        value: false,
    },
    Word {
        words: &["lambda"],
        help: "a lambda is written with `=>`: `x => x + 1`",
        value: false,
    },
    Word {
        words: &["switch", "case"],
        help: "`match` compares a value with patterns: `match x: 1 => … ;;`",
        value: false,
    },
    Word {
        words: &["try", "catch", "except", "raise", "throw"],
        help: "fung has no exceptions: a function that can fail returns `Err(…)`; handle it with `?`, `!` or `match`",
        value: false,
    },
    Word {
        words: &["from"],
        help: "names are imported with `import m (a, b)`",
        value: false,
    },
    Word {
        words: &["end", "endif", "fi", "done"],
        help: "a block closes with `;;`",
        value: false,
    },
    Word {
        words: &["null", "undefined", "nullptr"],
        help: "fung's empty value is `nil`",
        value: true,
    },
];

/// The help for `name` used as a keyword, if it is a habit.
pub fn word(name: &str) -> Option<&'static str> {
    WORDS
        .iter()
        .find(|w| w.words.contains(&name))
        .map(|w| w.help)
}

/// The help for an undefined name that another language has as a value
/// (`null`).
pub fn value_word(name: &str) -> Option<&'static str> {
    WORDS
        .iter()
        .find(|w| w.value && w.words.contains(&name))
        .map(|w| w.help)
}

/// Whether `name` is a word that closes a block elsewhere (`end`).
pub fn is_block_end(name: &str) -> bool {
    WORDS
        .iter()
        .any(|w| w.words.contains(&"end") && w.words.contains(&name))
}

/// Operators of other languages, with fung's spelling.
pub const OPERATORS: &[(&str, &str)] = &[
    ("&&", "fung writes `and`"),
    ("||", "fung writes `or`"),
    (
        "!",
        "fung writes `not x`; a `!` after a value unwraps an `Ok`",
    ),
    (
        "->",
        "a lambda is written with `=>`: `(a, b) => a + b`; `->` only gives a function's return type",
    ),
    (
        "{",
        "a block starts with `:` and closes with `;;`: `fn f(x): … ;;`, `if c: … ;;`",
    ),
    (
        "++",
        "fung has no `++`: bind a new name (`m = n + 1`) or compute it in one expression",
    ),
    ("===", "fung writes `==`"),
    (
        "!==",
        "fung writes `!=`; to compare an unwrapped result, put a space after the `!`: `x! == y`",
    ),
];

/// The help for an operator habit (`&&`), if it is one.
pub fn operator(op: &str) -> Option<&'static str> {
    OPERATORS.iter().find(|(o, _)| *o == op).map(|(_, h)| *h)
}

/// The help for a compound assignment (`+=`).
pub fn compound(op: &str) -> String {
    format!("fung has no `{op}=`: bind a new name (`m = n {op} 1`) or compute it in one expression")
}

/// The help for an assignment to a part of a value (`m.a = 2`,
/// `xs[0] = 2`).
pub const IN_PLACE: &str = "a value is never changed in place: make a changed copy and give it a name of its own (`put(m, k, v)` for a map, slices and `+` for a list)";

/// The help for `++` between two values (`"a" ++ "b"`).
pub const JOIN: &str = "strings and lists join with `+`";

/// The help for a reserved word written where a name is bound.
pub fn reserved(word: &str) -> String {
    format!("`{word}` is a reserved word, so it cannot be a name; pick another one")
}

/// The help for `a ?? b`: two `?` unwrap two results, and a default has
/// its own two operators (D185).
pub const DEFAULT: &str = "a default is written `a ~ b` (when `a` is `nil`) or `a ~! b` (when `a` is an `Err`); `??` unwraps two results";

/// The help for `=` where a condition or an argument goes on.
pub const COMPARE: &str = "to compare, write `==`; `=` binds a name, and only as a statement";

/// The help for `=` between a lambda's parameters (FE96).
pub const LAMBDA_DEFAULT: &str = "a lambda's parameter has no default: write `fn(a, b = 2): … ;;`";

/// The help for a type on a lambda's parameter (FE102).
pub const LAMBDA_TYPE: &str = "a lambda's parameter has no type: write `fn(a: int): … ;;`";

/// The help for a rest parameter of a lambda (FE102).
pub const LAMBDA_REST: &str = "a lambda has no rest parameter: write `fn(...xs): … ;;`";

/// The help for `then … else` at the top of a slice's end (E0125): it
/// may be one end, or the whole index (FE102).
pub const SLICE_THEN: &str = "put the end in parentheses, `xs[(c then 0 else 1)..]`; to index with a range it chooses, the whole index: `xs[(c then 0..2 else 2..4)]`";

/// The help for `=` between a call's arguments.
pub const NAMED_ARG: &str = "a named argument is written `name: value`; to compare, write `==`";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_a_plain_name_not_a_fung_keyword() {
        for w in WORDS {
            for name in w.words {
                assert!(
                    !crate::lexer::Kind::keywords()
                        .iter()
                        .any(|(k, _)| k == name),
                    "{name}"
                );
            }
        }
        assert!(is_block_end("end") && !is_block_end("let"));
        assert_eq!(value_word("null"), Some("fung's empty value is `nil`"));
        assert_eq!(value_word("let"), None);
        assert_eq!(word("elif"), Some("fung writes `else if`"));
    }

    /// `for` is a statement (D174): what fung lacks is a loop on a
    /// condition (FE102).
    #[test]
    fn the_help_for_while_names_what_is_missing() {
        let h = word("while").unwrap();
        assert!(h.starts_with("fung has no loop on a condition: "), "{h}");
        assert!(h.contains("`for x in xs:`"), "{h}");
    }
}
