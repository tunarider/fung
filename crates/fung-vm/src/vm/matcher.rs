//! Pattern matching: one place holds what every pattern means (09). The
//! front end's pattern tree is linked into `RtPattern`, whose literals are
//! values and whose tag names are symbols, so MATCH compares without
//! converting anything.

use std::rc::Rc;

use fung_front::bytecode::{PatKind, Pattern};

use super::link::{Prelude, constant};
use crate::value::{Globals, Sym, Value, equal, intern};

/// A linked pattern node.
#[derive(Debug)]
pub enum RtPattern {
    /// `_`
    Wild,
    /// A name: writes the matched value into a slot or global.
    Bind { global: bool, index: usize },
    /// A literal compared with `==`.
    Lit(Value),
    /// `Name(p…)`
    Tag { name: Sym, kids: Vec<RtPattern> },
    /// `(p, …)`
    Tuple(Vec<RtPattern>),
    /// `[p, …]`; `rest` is `None` for an exact length.
    List {
        kids: Vec<RtPattern>,
        rest: Option<Box<RtPattern>>,
    },
    /// `{k: p, …}`; `rest` is `None` for exactly the keys written (D114).
    Map {
        keys: Vec<Vec<u8>>,
        kids: Vec<RtPattern>,
        rest: Option<Box<RtPattern>>,
    },
    /// `p | p`
    Alt(Vec<RtPattern>),
}

/// Links a front-end pattern.
pub(super) fn link_pattern(p: &Pattern, prelude: &Prelude) -> RtPattern {
    let kids = || p.kids.iter().map(|k| link_pattern(k, prelude)).collect();
    match p.kind {
        PatKind::Wild => RtPattern::Wild,
        PatKind::Bind => RtPattern::Bind {
            global: p.global,
            index: p.index,
        },
        PatKind::Lit => RtPattern::Lit(match &p.lit {
            Some(c) => constant(c, prelude),
            None => Value::Nil,
        }),
        PatKind::Tag => RtPattern::Tag {
            name: intern(&p.name),
            kids: kids(),
        },
        PatKind::Tuple => RtPattern::Tuple(kids()),
        PatKind::List => RtPattern::List {
            kids: kids(),
            rest: p.rest.as_ref().map(|r| Box::new(link_pattern(r, prelude))),
        },
        PatKind::Map => RtPattern::Map {
            keys: p.keys.clone(),
            kids: kids(),
            rest: p.rest.as_ref().map(|r| Box::new(link_pattern(r, prelude))),
        },
        PatKind::Alt => RtPattern::Alt(kids()),
    }
}

/// Where a match writes the names it binds: the frame's slots and its
/// module's globals.
pub(super) struct Binder<'a> {
    pub stack: &'a mut [Option<Value>],
    pub base: usize,
    pub globals: &'a Globals,
    /// Global writes held back until the whole pattern has matched.
    pub pending: Vec<(usize, Value)>,
}

/// Whether `v` matches `p`, a pattern that binds no name: a parameter's
/// (D190), tested by the call before the function has a frame.
pub(super) fn fits(v: &Value, p: &RtPattern, globals: &Globals) -> bool {
    let mut b = Binder {
        stack: &mut [],
        base: 0,
        globals,
        pending: Vec::new(),
    };
    b.matches(v, p)
}

impl Binder<'_> {
    /// Tests `v` against `p`, writing each bound slot as it goes and
    /// holding the globals in `pending` for `commit`. A failed match may
    /// have written some slots already; the compiler never reads a name
    /// from a failed arm, so those writes are harmless (an invariant of
    /// the compiler's slot rule, not checked here: VM36). A global is
    /// different: the REPL goes on after a failed destructuring, and must
    /// see every global as it was.
    pub fn matches(&mut self, v: &Value, p: &RtPattern) -> bool {
        match p {
            RtPattern::Wild => true,
            RtPattern::Bind { global, index } => {
                if *global {
                    self.pending.push((*index, v.clone()));
                } else {
                    self.stack[self.base + index] = Some(v.clone());
                }
                true
            }
            // A scalar of the literal's own type is compared here; the
            // rest goes to the value layer's `equal` (VM29).
            RtPattern::Lit(lit) => match (v, lit) {
                (Value::Int(a), Value::Int(b)) => a == b,
                (Value::Sym(a), Value::Sym(b)) => a == b,
                (Value::Bool(a), Value::Bool(b)) => a == b,
                (Value::Nil, Value::Nil) => true,
                _ => equal(v, lit),
            },
            RtPattern::Tag { name, kids } => match v {
                Value::Tag(t) if t.name == *name => self.all(&t.args, kids),
                _ => false,
            },
            RtPattern::Tuple(kids) => match v {
                Value::Tuple(t) => self.all(t, kids),
                _ => false,
            },
            RtPattern::List { kids, rest } => {
                let Value::List(l) = v else {
                    return false;
                };
                let n = kids.len();
                if l.len() < n || (rest.is_none() && l.len() != n) {
                    return false;
                }
                // Only the first n items are matched one by one; the rest
                // is a slice of the same list (O(log n) for big lists, VA59).
                for (i, k) in kids.iter().enumerate() {
                    let item = l.at(i).expect("checked against the length");
                    if !self.matches(item, k) {
                        return false;
                    }
                }
                match rest.as_deref() {
                    None | Some(RtPattern::Wild) => true,
                    Some(r) => {
                        let tail = if n == 0 {
                            v.clone()
                        } else {
                            Value::List(Rc::new(l.slice(n, l.len())))
                        };
                        self.matches(&tail, r)
                    }
                }
            }
            RtPattern::Map { keys, kids, rest } => {
                let Value::Map(m) = v else {
                    return false;
                };
                // The keys of a pattern are distinct (E0113), so a map
                // with each of them and no more is exactly as long.
                if m.len() < keys.len() || (rest.is_none() && m.len() != keys.len()) {
                    return false;
                }
                let found = keys
                    .iter()
                    .zip(kids)
                    .all(|(k, p)| m.get(k).is_some_and(|item| self.matches(item, p)));
                match rest.as_deref() {
                    _ if !found => false,
                    None | Some(RtPattern::Wild) => true,
                    Some(r) => {
                        // the other entries, in the map's order
                        let others = if keys.is_empty() {
                            v.clone()
                        } else {
                            let mut others = (**m).clone();
                            for k in keys {
                                others.remove_shared(k);
                            }
                            Value::Map(Rc::new(others))
                        };
                        self.matches(&others, r)
                    }
                }
            }
            RtPattern::Alt(alts) => {
                let mark = self.pending.len();
                alts.iter().any(|alt| {
                    self.pending.truncate(mark);
                    self.matches(v, alt)
                })
            }
        }
    }

    /// Writes the globals a successful match bound.
    pub fn commit(self) {
        if self.pending.is_empty() {
            return;
        }
        let mut table = self.globals.borrow_mut();
        let old: Vec<Option<Value>> = self
            .pending
            .into_iter()
            .map(|(i, v)| table[i].replace(v))
            .collect();
        // The old values drop after the table's borrow ends.
        drop(table);
        drop(old);
    }

    /// Matches items against patterns pairwise; lengths must agree.
    fn all(&mut self, items: &[Value], pats: &[RtPattern]) -> bool {
        items.len() == pats.len() && items.iter().zip(pats).all(|(x, p)| self.matches(x, p))
    }
}
