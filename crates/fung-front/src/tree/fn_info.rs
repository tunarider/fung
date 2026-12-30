//! Literal payloads of `fn`, `typealias` and `import` nodes.

use std::fmt;

use super::Node;
use crate::source::Pos;

/// One alternative of a type annotation (07) as the parser read it: a
/// type name where it is written. After resolve, aliases are expanded and
/// only the names the runtime checks are left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeTerm {
    pub name: String,
    pub pos: Pos,
}

impl TypeTerm {
    pub fn plain(name: &str, pos: Pos) -> TypeTerm {
        TypeTerm {
            name: name.to_string(),
            pos,
        }
    }
}

impl fmt::Display for TypeTerm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// Union alternatives joined by `|`.
fn write_union(f: &mut fmt::Formatter<'_>, alts: &[TypeTerm]) -> fmt::Result {
    for (i, t) in alts.iter().enumerate() {
        if i > 0 {
            f.write_str("|")?;
        }
        write!(f, "{t}")?;
    }
    Ok(())
}

/// One declared parameter of a function.
#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub pos: Pos,
    /// Union alternatives; `None` means unchecked.
    pub types: Option<Vec<TypeTerm>>,
    pub has_default: bool,
    /// `...name`: collects surplus positional arguments.
    pub rest: bool,
    /// A destructuring parameter: desugar gives it a hidden name.
    pub pattern: Option<Box<Node>>,
    /// That pattern without its names, once desugar took it: what a call
    /// tests the argument against (D190). The names are bound by the
    /// match at the top of the body.
    pub shape: Option<Box<Node>>,
}

/// Where a closure copies a captured value from when it is created.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptureKind {
    /// The creating frame's slot `index`.
    Local,
    /// The creating closure's `captured[index]`.
    Captured,
    /// The creating frame's own closure.
    SelfFn,
    /// The file variable `globals[index]`, as it is right now.
    Global,
}

/// One value a function copies from its enclosing function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Capture {
    pub kind: CaptureKind,
    pub index: usize,
}

/// The literal of an `(import ...)` node.
#[derive(Clone, Debug)]
pub struct Import {
    /// `fs` or `./lib/rename`.
    pub spec: String,
    /// Written as a string: a file path.
    pub is_path: bool,
    /// After `as`; empty if none.
    pub alias: String,
    /// The `(a, b)` list; `None` if absent.
    pub names: Option<Vec<String>>,
    /// One per `names` entry, for errors.
    pub name_pos: Vec<Pos>,
    /// Where the module name this import binds is written, and its length
    /// in characters: the alias after `as`, else the module name or the
    /// path string. Diagnostics about that name underline it.
    pub bind_pos: Pos,
    pub bind_len: usize,
}

impl fmt::Display for Import {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_path {
            f.write_str(&crate::diag::quote(&self.spec))?;
        } else {
            f.write_str(&self.spec)?;
        }
        if !self.alias.is_empty() {
            write!(f, " as {}", self.alias)?;
        }
        if let Some(names) = &self.names {
            write!(f, " ({})", names.join(", "))?;
        }
        Ok(())
    }
}

/// The literal of a `(typealias ...)` node.
#[derive(Clone, Debug)]
pub struct TypeAlias {
    pub name: String,
    /// Where the alias name is written, for errors about the name.
    pub name_pos: Pos,
    pub alts: Vec<TypeTerm>,
}

impl fmt::Display for TypeAlias {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// The literal of an `(fn ...)` node. The parser fills the declaration;
/// resolve fills `num_locals` and `captures`.
#[derive(Clone, Debug)]
pub struct FnInfo {
    /// Empty for lambdas and anonymous fns.
    pub name: String,
    /// Where the name is written (the `fn` keyword when there is none),
    /// for errors about the name.
    pub name_pos: Pos,
    pub params: Vec<Param>,
    /// `None` means unchecked.
    pub ret: Option<Vec<TypeTerm>>,
    /// The synthetic function of a `for`: `return` and `?` inside are
    /// E0211 (D143).
    pub for_body: bool,
    /// Written as a lambda `=>` (the formatter and messages show it so;
    /// it means what an anonymous `fn` does, D142).
    pub lambda: bool,
    pub num_locals: usize,
    /// The slots of the names the function binds and never reads, its
    /// parameters too: a tail call takes their values along (D162, D172).
    /// No other name has such a slot.
    pub held: Vec<usize>,
    pub captures: Vec<Capture>,
    /// Every name the function gives a slot, with the slot, in the order
    /// they are bound (`Node::decl` counts into it from 1). `fung dump`
    /// shows them; nothing else reads them.
    pub locals: Vec<(usize, String)>,
    /// The name each of `captures` has in the source.
    pub capture_names: Vec<String>,
}

/// The signature for dumps: `add(a, b=?)->int`, `(x)` for lambdas.
impl fmt::Display for FnInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        f.write_str("(")?;
        for (i, p) in self.params.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            if p.rest {
                f.write_str("...")?;
            }
            if let Some(pat) = &p.pattern {
                write!(f, "{pat}")?;
            }
            f.write_str(&p.name)?;
            if let Some(t) = &p.types {
                f.write_str(":")?;
                write_union(f, t)?;
            }
            if p.has_default {
                f.write_str("=?")?;
            }
        }
        f.write_str(")")?;
        if let Some(r) = &self.ret {
            f.write_str("->")?;
            write_union(f, r)?;
        }
        Ok(())
    }
}
