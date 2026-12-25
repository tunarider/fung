//! Literals where a type annotation stands (D113): a parameter's default,
//! a value the function returns, an argument of a call whose function is
//! known. When the syntax shows the value's type (`value::known_type`)
//! and the annotation does not take it, the run's error (E0403, E0404)
//! is a compile error, with the run's wording: the union as the run
//! writes it (aliases expanded, joined with ` | `), the type as the run
//! names it.
//!
//! A literal at the end of a branch is a literal written where the
//! expression stands (D176): each place looks through `ends`.

use super::call::Sig;
use super::lit_str;
use super::value::known_type;
use crate::diag::{Arg, Diag, error};
use crate::tree::{Head, Node, Param, TypeTerm};

/// The type `lit`'s syntax shows, when the union `types` does not take
/// it (as `fung-vm`'s `TypeSet::matches`): `any` takes everything, `num`
/// an int or a float, a tag name the tag's values and its symbol.
fn refused<'n>(types: &[String], lit: &'n Node) -> Option<&'n str> {
    let t = known_type(lit)?;
    let takes = |a: &str| match a {
        "any" => true,
        "num" => matches!(t, "int" | "float"),
        _ => a == t || (lit.head == Head::Symbol && lit_str(lit) == a),
    };
    (!types.iter().any(|a| takes(a))).then_some(t)
}

/// E0403 for the first literal `value` ends in that parameter `name` of
/// type `types` refuses, where that literal is written.
fn argument(name: &str, types: &[String], value: &Node) -> Option<Diag> {
    let mut lits = Vec::new();
    ends(value, &mut lits);
    let (got, at) = lits
        .into_iter()
        .find_map(|l| refused(types, l).map(|got| (got, l.pos)))?;
    let args = vec![
        Arg::Str(name.to_string()),
        Arg::Str(types.join(" | ")),
        Arg::Str(got.to_string()),
    ];
    Some(error("E0403", at, args))
}

fn names(types: &[TypeTerm]) -> Vec<String> {
    types.iter().map(|t| t.name.clone()).collect()
}

/// A parameter's default (`fn f(a: int = "x")`), `p` with its types
/// expanded.
pub(super) fn default_error(p: &Param, default: &Node) -> Option<Diag> {
    argument(&p.name, &names(p.types.as_ref()?), default)
}

/// The first literal argument of a call that its parameter's annotation
/// refuses, in the order of the parameters (as the run checks them).
/// Positional arguments before a spread, and named ones. `kept` gives
/// what a partial application wrote for the hidden name its call passes
/// (SP109): that name is not the writer's, so nothing is followed (D164).
pub(super) fn argument_error<'n>(
    sig: &Sig,
    args: &'n [Node],
    kept: &dyn Fn(&str) -> Option<&'n Node>,
) -> Option<Diag> {
    let written = |a: &'n Node| match a.head {
        Head::Name => kept(lit_str(a)).unwrap_or(a),
        _ => a,
    };
    let n = sig.params.len();
    let fixed = if n > 0 && sig.params[n - 1].rest {
        n - 1
    } else {
        n
    };
    let mut bound: Vec<Option<&Node>> = vec![None; fixed];
    let mut i = 0;
    let mut spread = false;
    for a in args {
        match a.head {
            Head::Spread => spread = true,
            Head::Named => {
                let at = sig.params[..fixed]
                    .iter()
                    .position(|p| p.name == lit_str(a));
                if let Some(j) = at {
                    bound[j] = a.kids.first().map(written);
                }
            }
            _ if !spread => {
                if i < fixed {
                    bound[i] = Some(written(a));
                }
                i += 1;
            }
            _ => {}
        }
    }
    sig.params[..fixed]
        .iter()
        .zip(bound)
        .find_map(|(p, lit)| argument(&p.name, p.types.as_ref()?, lit?))
}

/// E0404 for each literal the function returns that its return type
/// `ret` (expanded) refuses: where the body ends, every branch end there
/// (`ends`), and every `return` (not those of a function inside).
pub(super) fn return_errors(ret: &[TypeTerm], body: &Node, errs: &mut Vec<Diag>) {
    let mut lits = Vec::new();
    ends(body, &mut lits);
    returns(body, &mut lits);
    lits.sort_by_key(|n| (n.pos.line, n.pos.col));
    let ret = names(ret);
    for lit in lits {
        if let Some(got) = refused(&ret, lit) {
            let args = vec![Arg::Str(ret.join(" | ")), Arg::Str(got.to_string())];
            errs.push(error("E0404", lit.pos, args));
        }
    }
}

/// The literals `n`'s value ends in, a literal written there or at the
/// end of a branch (D176): the last expression of a block, each branch
/// of an `if` with `else`, of `then … else` and of `match`, and the right
/// side of `??`, `and` and `or` (D167). Whether every end is one: a value
/// that passes through (the left side of `??`) or an end that is no
/// literal says no.
pub(super) fn ends<'n>(n: &'n Node, out: &mut Vec<&'n Node>) -> bool {
    if known_type(n).is_some() {
        out.push(n);
        return true;
    }
    match n.head {
        Head::Do => n.kids.last().is_some_and(|last| ends(last, out)),
        // a block if; the `nil` the parser puts for a missing `else` is
        // E0223's
        Head::If if n.kids[1].head == Head::Do => {
            let then = ends(&n.kids[1], out);
            n.kids[2].head != Head::Nil && ends(&n.kids[2], out) && then
        }
        // `a and b` is `(if a (bool b) false)`, `a or b` `(if a true
        // (bool b))`: the right side is a branch, and what it ends in
        // that is no bool is E0505's
        Head::If => {
            for k in n.kids[1..].iter().filter(|k| bool_check(k)) {
                let from = out.len();
                ends(&k.kids[0], out);
                let bools: Vec<&Node> = out
                    .drain(from..)
                    .filter(|l| known_type(l) == Some("bool"))
                    .collect();
                out.extend(bools);
            }
            false
        }
        Head::Then => {
            let then = ends(&n.kids[1], out);
            ends(&n.kids[2], out) && then
        }
        Head::Match => {
            let mut all = n.kids.len() > 1;
            for arm in &n.kids[1..] {
                all &= ends(&arm.kids[2], out);
            }
            all
        }
        // the right side is a branch only when the left can be nil or
        // an `Err`
        Head::Coalesce => {
            if !passes(&n.kids[0]) {
                ends(&n.kids[1], out);
            }
            false
        }
        _ => false,
    }
}

/// Whether `left ?? …` is always `left`'s own value: every end of
/// `left` is a literal that is neither nil nor an `Err`, so nothing
/// reaches the right side (when none of them is an `Ok` either, the
/// `??` is E0243).
fn passes(left: &Node) -> bool {
    // a `??` on the left never has only literal ends (its own left
    // passes through): not asked, so a chain `a ?? b ?? c` stays linear
    if left.head == Head::Coalesce {
        return false;
    }
    let mut lits = Vec::new();
    ends(left, &mut lits)
        && lits
            .iter()
            .all(|l| known_type(l).is_some_and(|t| t != "nil" && t != "Err"))
}

/// `(bool b)`: the check `and`/`or` put on their right side.
pub(super) fn bool_check(n: &Node) -> bool {
    n.head == Head::Op && n.kids.len() == 1 && lit_str(n) == crate::tree::BOOL_CHECK
}

/// The literals the `return`s in `n` return, outside functions inside.
fn returns<'n>(n: &'n Node, out: &mut Vec<&'n Node>) {
    match n.head {
        Head::Fn => {}
        Head::Return => {
            ends(&n.kids[0], out);
        }
        _ => {
            for k in &n.kids {
                returns(k, out);
            }
        }
    }
}
