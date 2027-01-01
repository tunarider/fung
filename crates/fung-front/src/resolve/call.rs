//! Calls whose callee is known at compile time (D43): a top-level fn of
//! the file, a prelude function, a member of an imported module. Their
//! argument count and names are checked here with the codes and messages
//! the call gets at run time (`fung-vm` `vm/call.rs`, `bind_in_place`), so
//! `fung check` finds what running would.

use super::{Resolver, lit_str};
use crate::diag::{Arg, Diag, Owner, error};
use crate::source::{FileId, Pos};
use crate::tree::{FnInfo, Head, Node};

/// One parameter of a known function, as a call binds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigParam {
    pub name: String,
    pub default: bool,
    pub rest: bool,
    /// The parameter's type annotation with aliases expanded, as the run
    /// checks it (D113); `None` when unchecked.
    pub types: Option<Vec<String>>,
    /// Where it is declared, for the note of a call error that names it
    /// (D200); unknown (line 0) for a built-in function's.
    pub decl: Pos,
}

/// No declaration to point at: a built-in function's parameter.
const NO_DECL: Pos = Pos {
    file: FileId(0),
    line: 0,
    col: 0,
};

/// The parameters of a known function, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sig {
    pub params: Vec<SigParam>,
    /// A builtin known to have no effect (the spec's `pure` mark, D39):
    /// a call of it as a statement is E0234.
    pub pure: bool,
    /// The name the function's own errors give it, when that is not the
    /// name a module exports it under (`adder = (a, b) => a + b` is "the
    /// function"); `None` for a function exported under its own name.
    pub name: Option<String>,
    /// With `pure`: the parameters whose function arguments it calls, so
    /// a call of it has no effect only when those have none (D141).
    pub calls: Vec<usize>,
    /// A function of this file written in fung: where its body is, whose
    /// effects say whether it is pure (D141, `effect`).
    pub body: Option<super::effect::FnKey>,
    /// With `pure`, for a function of another file: what its defaults
    /// are as far as their effects go (FE91). `(j, ps)`: a call that
    /// leaves the parameter `j` out gives it a value with no effect when
    /// the values of the parameters `ps` have none. A default not listed
    /// is not known. In this file the defaults themselves are read
    /// (`Resolver::defaults`).
    pub unset: Vec<(usize, Vec<usize>)>,
}

/// What the errors of a function made without a name call it (`fung-vm`
/// `vm/call.rs`).
pub const NAMELESS: &str = "the function";

impl Sig {
    /// The parameters typed `fn`: those a function of the spec marked
    /// `pure` calls (D175), by index.
    pub fn fn_params(&self) -> Vec<usize> {
        self.params
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.types
                    .as_ref()
                    .is_some_and(|ts| ts.iter().any(|t| t == "fn"))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// A parameter list as `spec/builtins.txt` writes it: `xs, sep=?`,
    /// `...args`, `d: dur`, `cut: str | nil=?`, or nothing.
    pub fn parse(list: &str) -> Sig {
        let params = list
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| {
                // `name`, `name=?`, `...name`, each with `: a | b` after
                // the name when the parameter takes only those types
                let (p, default) = match p.strip_suffix("=?") {
                    Some(p) => (p, true),
                    None => (p, false),
                };
                let (p, rest) = match p.strip_prefix("...") {
                    Some(p) => (p, true),
                    None => (p, false),
                };
                let (name, types) = match p.split_once(':') {
                    Some((name, t)) => (
                        name.trim(),
                        Some(t.split('|').map(|a| a.trim().to_string()).collect()),
                    ),
                    None => (p, None),
                };
                SigParam {
                    name: name.to_string(),
                    default,
                    rest,
                    types,
                    decl: NO_DECL,
                }
            })
            .collect();
        Sig {
            params,
            pure: false,
            name: None,
            calls: Vec::new(),
            body: None,
            unset: Vec::new(),
        }
    }

    /// `parse`, marked pure when `pure` (D39); a pure one calls the
    /// arguments of its parameters `f` and `pred` (D141).
    pub fn parse_marked(list: &str, pure: bool) -> Sig {
        let mut sig = Sig {
            pure,
            ..Sig::parse(list)
        };
        if pure {
            sig.calls = super::effect::spec_calls(&sig);
        }
        sig
    }

    /// The parameters of a fn as written (after desugar: a pattern
    /// parameter has its hidden `$` name), without their types
    /// (`Resolver::sig_of` adds them).
    pub fn of(info: &FnInfo) -> Sig {
        let params = info
            .params
            .iter()
            .map(|p| SigParam {
                name: p.name.clone(),
                default: p.has_default,
                rest: p.rest,
                types: None,
                decl: p.pos,
            })
            .collect();
        Sig {
            params,
            pure: false,
            name: None,
            calls: Vec::new(),
            body: None,
            unset: Vec::new(),
        }
    }

    /// The parameters without where they are declared: a built-in
    /// function written in fung reads like one written in Rust (VA19).
    pub fn undeclared(mut self) -> Sig {
        for p in &mut self.params {
            p.decl = NO_DECL;
        }
        self
    }

    /// Whose parameter `i` is, for a call error that names it (D200):
    /// `name` is what the function's errors call it.
    pub(super) fn owner(&self, name: &str, i: usize) -> Owner {
        let p = &self.params[i];
        Owner::new(&p.name, i + 1, name, p.decl)
    }

    /// The list as [`Sig::parse`] reads it.
    pub fn list(&self) -> String {
        self.params
            .iter()
            .map(|p| {
                let types = match &p.types {
                    Some(t) => format!(": {}", t.join(" | ")),
                    None => String::new(),
                };
                if p.rest {
                    format!("...{}{types}", p.name)
                } else if p.default {
                    format!("{}{types}=?", p.name)
                } else {
                    format!("{}{types}", p.name)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The first error binding these arguments gives, as `bind_in_place`
    /// finds it: too many positional arguments (E0402), a named one that
    /// is no parameter (E0406) or fills one already filled (E0405), a
    /// parameter left without a value (E0407).
    ///
    /// A spread (`...xs`, D45) is the last positional argument and says
    /// that zero or more follow (D199): the ones written before it are
    /// the fewest the call gives. An error that more arguments cannot
    /// take away is found here as in any call; the one they may take
    /// away, a parameter left without a value, is the call's.
    pub(super) fn check(&self, name: &str, args: &[Node], pos: Pos) -> Option<Diag> {
        let n = self.params.len();
        let rest = n > 0 && self.params[n - 1].rest;
        let fixed = if rest { n - 1 } else { n };
        let spread = args.iter().any(|a| a.head == Head::Spread);
        // the positional arguments written: all of them, or the fewest
        let npos = args
            .iter()
            .filter(|a| a.head != Head::Named && a.head != Head::Spread)
            .count();
        let named: Vec<&str> = args
            .iter()
            .filter(|a| a.head == Head::Named)
            .map(lit_str)
            .collect();
        if named.is_empty() && npos == n && !rest && !spread {
            return None;
        }
        if npos > fixed && !rest {
            let got = match spread {
                true => Arg::Str(format!("at least {npos}")),
                false => Arg::Int(npos as i64),
            };
            let args = vec![Arg::Str(name.to_string()), Arg::Int(fixed as i64), got];
            return Some(error("E0402", pos, args));
        }
        // Each name is looked up in a table made once, and what the names
        // fill is marked once: a call with many named arguments is checked
        // in linear time.
        let slots: std::collections::HashMap<&str, usize> = self.params[..fixed]
            .iter()
            .enumerate()
            .rev()
            .map(|(i, p)| (p.name.as_str(), i))
            .collect();
        let mut filled = vec![false; fixed];
        for k in &named {
            let Some(&i) = slots.get(k) else {
                return Some(no_such(name, k, pos));
            };
            if i < npos {
                let d = error("E0405", pos, vec![Arg::Str(k.to_string())]);
                return Some(d.owned(self.owner(name, i)));
            }
            filled[i] = true;
        }
        if spread {
            return None;
        }
        let unfilled = self.params[..fixed].iter().zip(&filled).enumerate();
        for (i, (p, filled)) in unfilled.skip(npos.min(fixed)) {
            if p.default || *filled {
                continue;
            }
            // a parameter with no name in the source (`$`) by its place
            let which = if crate::tree::is_hidden(&p.name) {
                (i + 1).to_string()
            } else {
                format!("`{}`", p.name)
            };
            let d = error("E0407", pos, vec![Arg::Str(which)]);
            return Some(d.owned(self.owner(name, i)));
        }
        None
    }
}

/// E0406 for the named argument `k` that `name` has no parameter for.
fn no_such(name: &str, k: &str, pos: Pos) -> Diag {
    error(
        "E0406",
        pos,
        vec![Arg::Str(name.to_string()), Arg::Str(k.to_string())],
    )
}

impl Resolver<'_> {
    /// A fn's parameters with their type annotations expanded (D113).
    /// The parameters of the fn node `n`, with where its body is (D141).
    pub(super) fn sig_of_node(&mut self, n: &Node) -> Sig {
        let mut sig = self.sig_of(super::fn_info(n));
        sig.body = Some(super::effect::key(n));
        sig
    }

    pub(super) fn sig_of(&mut self, info: &FnInfo) -> Sig {
        let mut sig = Sig::of(info);
        for (s, p) in sig.params.iter_mut().zip(&info.params) {
            if let Some(t) = &p.types {
                let names: Vec<String> = self
                    .expand_types(t, p.pos)
                    .into_iter()
                    .map(|t| t.name)
                    .collect();
                s.types = Some(names).filter(|n| !n.is_empty());
            }
        }
        sig
    }

    /// Notes the top-level names whose one binding `name = …` is visibly a
    /// function (D110, D178), before the top-level fns are resolved: a fn reads the
    /// file's constants when called, so its calls of one are checked too.
    /// In order, so a name bound to an earlier such name is known. Not in
    /// the REPL, where a later input may bind the name again.
    pub(super) fn note_functions(&mut self, rest: &[&Node]) {
        if self.opts.redefine {
            return;
        }
        for k in rest {
            if k.head != Head::Let {
                continue;
            }
            let Some(&slot) = bound_name(&k.kids[0]).and_then(|name| self.slots.get(name)) else {
                continue;
            };
            if let Some(known) = self.function_value(&k.kids[1], None) {
                self.global_sigs.insert(slot, known);
            }
        }
    }

    /// Notes what the name an assignment `name = …` binds holds when it
    /// is visibly a function (D110, D178): a call through it is checked
    /// as the function's own call is, in every block. `target` and
    /// `value` as written, `got` the value resolved.
    pub(super) fn note_bound_functions(&mut self, target: &Node, value: &Node, got: &Node) {
        let Some(name) = bound_name(target) else {
            return;
        };
        let Some(known) = self.function_value(value, Some(got)) else {
            return;
        };
        let Some(b) = self.cur_block().names.get(name).copied() else {
            return;
        };
        if self.cur_block().file {
            if self.opts.redefine {
                return;
            }
            self.global_sigs.insert(b.index, known.clone());
        }
        self.cur_block().sigs.insert(name.to_string(), known);
    }

    /// The function `value` (as written; `got` resolved, or `None` before
    /// the file's names are resolved) is sure to be, with the name its
    /// errors give it: a lambda or an anonymous `fn`, a partial
    /// application, or a known function's name (`known_callee`).
    pub(super) fn function_value(
        &mut self,
        value: &Node,
        got: Option<&Node>,
    ) -> Option<(String, Sig)> {
        match value.head {
            Head::Fn if super::value::is_lambda(value) => {
                Some((NAMELESS.to_string(), self.sig_of_node(value)))
            }
            // its lambda's body calls what the partial keeps, a known
            // function when the code shows one (FE65): pure when that is
            // (D141)
            Head::Do if super::value::partial_shape(value) => {
                let lambda = value.kids.last()?;
                Some((NAMELESS.to_string(), self.sig_of_node(lambda)))
            }
            _ => match got {
                Some(got) => self.known_callee(value, got),
                None => self.file_function(value),
            },
        }
    }

    /// `known_callee` for a value of a top-level statement before the
    /// file's names are resolved: a top-level fn or import, a constant
    /// noted already, a prelude function, a module member.
    fn file_function(&mut self, value: &Node) -> Option<(String, Sig)> {
        match value.head {
            Head::Name => {
                let name = lit_str(value);
                let slot = match self.fns[0].blocks[0].names.get(name) {
                    Some(b) if b.global => Some(b.index),
                    Some(_) => None,
                    None => self.slots.get(name).copied(),
                };
                if let Some(slot) = slot {
                    return self.global_sigs.get(&slot).cloned();
                }
                if !self.prelude.contains(name) {
                    return None;
                }
                let leaf = Node::leaf(
                    Head::Prelude,
                    value.pos,
                    crate::tree::Lit::Str(name.to_string()),
                );
                self.known_callee(value, &leaf)
            }
            Head::Field => self.known_callee(value, value),
            _ => None,
        }
    }

    /// Resolves `(call f args…)` and checks it when `f` is known. A call
    /// of a function known to have no effect is noted for the check of
    /// discarded values (E0234, D39).
    pub(super) fn call(&mut self, n: &Node) -> Node {
        let kids: Vec<Node> = n.kids.iter().map(|k| self.walk(k)).collect();
        let known = self.function_value(&n.kids[0], Some(&kids[0]));
        let wrong = known
            .as_ref()
            .and_then(|(name, sig)| sig.check(name, &n.kids[1..], n.pos));
        // what the call binds is checked as the run does (D113): the
        // literals written as arguments, not what a name holds (D164)
        let wrong = wrong.or_else(|| {
            let (name, sig) = known.as_ref()?;
            super::annot::argument_error(name, sig, &n.kids[1..], &|name| self.kept.get(name))
        });
        self.note_call(n, &kids, known, wrong.is_some());
        self.errs.extend(wrong);
        Node::with_lit(n.head, n.pos, n.lit.clone(), kids)
    }

    /// The known function the name `callee` holds in the block that binds
    /// it, looking outward through the enclosing functions as a read
    /// does: a local `fn` (itself, inside its body), or what a partial
    /// application keeps (FE65). A name is bound once (D88), so the block
    /// that binds it says what it is.
    fn block_sig(&self, callee: &Node) -> Option<(String, Sig)> {
        if callee.head != Head::Name {
            return None;
        }
        let name = lit_str(callee);
        for f in self.fns.iter().rev() {
            if let Some(i) = f.innermost(name) {
                return f.blocks[i].sigs.get(name).cloned();
            }
            if f.self_name == name {
                return f.self_sig.clone().map(|sig| (name.to_string(), sig));
            }
        }
        None
    }

    /// The name and parameters of the function `callee` (as written) is
    /// sure to be, resolved to `got`: a top-level fn of the file or a
    /// member an import bound by name (`global_sigs`), a prelude
    /// function, or `m.f` of an imported module `m`.
    pub(super) fn known_callee(&self, callee: &Node, got: &Node) -> Option<(String, Sig)> {
        match got.head {
            Head::Global => {
                let crate::tree::Lit::Int(i) = got.lit else {
                    return None;
                };
                let top = self.global_sigs.get(&(i as usize)).cloned();
                top.or_else(|| self.block_sig(callee))
            }
            Head::Local | Head::Captured | Head::SelfFn => self.block_sig(callee),
            Head::Prelude => {
                let name = lit_str(got);
                let list = self.builtins().prelude_signature(name)?;
                let pure = self.builtins().prelude_pure(name);
                Some((name.to_string(), Sig::parse_marked(list, pure)))
            }
            Head::Field if callee.kids[0].head == Head::Name => {
                let info = self.module_names.get(lit_str(&callee.kids[0]))?;
                let member = &*crate::unicode::nfc(lit_str(got));
                let sig = info.sigs.get(member)?;
                let name = sig.name.clone().unwrap_or_else(|| member.to_string());
                Some((name, sig.clone()))
            }
            _ => None,
        }
    }
}

/// The name `target` binds when it is a name: `f` of `f = …`. Only a
/// direct binding says what a name holds (D178): a name a pattern takes
/// out of a value is found by matching, which is the run's to do.
fn bound_name(target: &Node) -> Option<&str> {
    matches!(target.head, Head::Name | Head::Pbind)
        .then(|| lit_str(target))
        .filter(|name| !matches!(*name, "" | "_"))
}
