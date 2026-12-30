//! Converts resolved pattern subtrees into the constant pattern trees the
//! VM interprets (09. 패턴 매칭).

use super::{Compiler, internal, lit_index, lit_str};
use crate::bytecode::{PatKind, Pattern};
use crate::consts::Const;
use crate::diag::Diag;
use crate::tree::{Head, Lit, Node};

fn pattern(kind: PatKind) -> Pattern {
    Pattern {
        kind,
        ..Pattern::default()
    }
}

fn build(n: &Node) -> Result<Pattern, Diag> {
    match n.head {
        Head::Pwild => Ok(pattern(PatKind::Wild)),
        Head::Pbind | Head::Prest => {
            let Some(r) = n.kids.first() else {
                if n.head == Head::Prest {
                    return Ok(pattern(PatKind::Wild));
                }
                return Err(internal(n.pos, "compiler: unresolved pattern name".into()));
            };
            Ok(Pattern {
                global: r.head == Head::Global,
                index: lit_index(r),
                ..pattern(PatKind::Bind)
            })
        }
        Head::Plit => {
            let lit = match &n.lit {
                Lit::Int(i) => Const::Int(*i),
                Lit::Float(f) => Const::Float(*f),
                Lit::Str(s) => Const::Str(s.clone()),
                Lit::Bytes(b) => Const::Bytes(b.clone()),
                Lit::Bool(b) => Const::Bool(*b),
                Lit::Dur(d) => Const::Dur(*d),
                _ => return Err(internal(n.pos, "compiler: unknown pattern literal".into())),
            };
            Ok(Pattern {
                lit: Some(lit),
                ..pattern(PatKind::Lit)
            })
        }
        Head::Pnil => Ok(Pattern {
            lit: Some(Const::Nil),
            ..pattern(PatKind::Lit)
        }),
        Head::Psym => Ok(Pattern {
            lit: Some(Const::Sym(lit_str(n).to_string())),
            ..pattern(PatKind::Lit)
        }),
        Head::Ptag => kids(
            Pattern {
                name: lit_str(n).to_string(),
                ..pattern(PatKind::Tag)
            },
            &n.kids,
        ),
        Head::Ptuple => kids(pattern(PatKind::Tuple), &n.kids),
        Head::Plist => {
            let mut p = pattern(PatKind::List);
            let items = split_rest(&mut p, &n.kids)?;
            kids(p, items)
        }
        Head::Pmap => {
            let mut p = pattern(PatKind::Map);
            for entry in split_rest(&mut p, &n.kids)? {
                p.kids.push(build(&entry.kids[0])?);
                p.keys.push(match &entry.lit {
                    Lit::Bytes(b) => b.clone(),
                    _ => lit_str(entry).as_bytes().to_vec(),
                });
            }
            Ok(p)
        }
        Head::Palt => kids(pattern(PatKind::Alt), &n.kids),
        h => Err(internal(
            n.pos,
            format!("compiler: unknown pattern {}", h.as_str()),
        )),
    }
}

/// The pattern constant of a destructuring parameter's shape (D190):
/// a pattern without names, so nothing in it is resolved.
pub(super) fn shape(n: &Node) -> Result<Pattern, Diag> {
    build(n)
}

/// How many alternatives that bind names a guarded pattern may spread
/// into (each nested `|` that binds multiplies them).
const MAX_ALTERNATIVES: usize = 256;

/// Whether a pattern binds a name: `_` and `..._` do not.
fn binds(n: &Node) -> bool {
    match n.head {
        Head::Pbind => true,
        Head::Prest => !n.kids.is_empty(),
        _ => n.kids.iter().any(binds),
    }
}

/// The alternatives of `n` that bind names, every such `|` moved to the
/// top, in the order they are tried: `Ok((a, _) | (_, a))` is
/// `Ok((a, _))`, `Ok((_, a))`. A guarded arm tries the guard with each in
/// turn (03), so a guard that fails on one alternative's bindings still
/// lets a later one match. A `|` that binds nothing (`1 | 2`) cannot
/// change what the guard sees, so it stays one `Alt` inside the pattern
/// (D131). More than [`MAX_ALTERNATIVES`] spread ones is E0230.
pub(super) fn alternatives(n: &Node) -> Result<Vec<Node>, Diag> {
    fn spread(n: &Node, limit: usize) -> Option<Vec<Node>> {
        if !binds(n) {
            return Some(vec![n.clone()]);
        }
        if n.head == Head::Palt {
            let mut out = Vec::new();
            for k in &n.kids {
                out.extend(spread(k, limit)?);
                if out.len() > limit {
                    return None;
                }
            }
            return Some(out);
        }
        // Every combination of the kids' alternatives, first kid slowest.
        let mut out = vec![Vec::<Node>::new()];
        for k in &n.kids {
            let ks = spread(k, limit)?;
            if out.len() * ks.len() > limit {
                return None;
            }
            out = out
                .iter()
                .flat_map(|pre| {
                    ks.iter().map(move |k| {
                        let mut v = pre.clone();
                        v.push(k.clone());
                        v
                    })
                })
                .collect();
        }
        Some(
            out.into_iter()
                .map(|kids| Node::with_lit(n.head, n.pos, n.lit.clone(), kids))
                .collect(),
        )
    }
    spread(n, MAX_ALTERNATIVES).ok_or_else(|| {
        crate::diag::error(
            "E0230",
            n.pos,
            vec![
                crate::diag::Arg::Str("alternatives that bind names in a guarded pattern".into()),
                crate::diag::Arg::Int(MAX_ALTERNATIVES as i64),
            ],
        )
    })
}

/// The items of a list or map pattern before its `...rest`, if it has
/// one: the rest goes into `p.rest`.
fn split_rest<'a>(p: &mut Pattern, items: &'a [Node]) -> Result<&'a [Node], Diag> {
    match items.split_last() {
        Some((last, init)) if last.head == Head::Prest => {
            p.rest = Some(Box::new(build(last)?));
            Ok(init)
        }
        _ => Ok(items),
    }
}

fn kids(mut p: Pattern, kids: &[Node]) -> Result<Pattern, Diag> {
    for k in kids {
        p.kids.push(build(k)?);
    }
    Ok(p)
}

impl Compiler<'_> {
    /// Registers a pattern constant and returns its index.
    pub(super) fn add_pattern(&mut self, n: &Node) -> Result<usize, Diag> {
        let p = build(n)?;
        // the slots it binds have their names from the instruction that
        // matches it, which follows
        let mut todo = vec![n];
        while let Some(k) = todo.pop() {
            if matches!(k.head, Head::Pbind | Head::Prest) {
                if let Some(r) = k.kids.first().filter(|r| r.head == Head::Local) {
                    self.name_slot(r);
                }
            } else {
                todo.extend(k.kids.iter().rev());
            }
        }
        self.proto.patterns.push(p);
        Ok(self.proto.patterns.len() - 1)
    }
}
