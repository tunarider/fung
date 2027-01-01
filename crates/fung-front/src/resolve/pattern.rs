//! Pattern bindings: destructuring assignments and match arms.

use std::collections::HashSet;

use super::scope::{Binding, Made};
use super::{Resolver, lit_str, name_error, ref_node, rune_len};
use crate::diag::{Arg, Diag, error};
use crate::source::Pos;
use crate::tree::{Head, Lit, Node};

/// How a pattern binds its names.
#[derive(Clone, Copy)]
pub(super) enum Mode {
    /// Like assignment (`bind_new`).
    Assign,
    /// Always a new name in the current block (a `match` arm, a `for`
    /// or parameter pattern); hiding an outer name is E0238 (D38, D122).
    Fresh,
}

fn binds(n: &Node) -> bool {
    matches!(n.head, Head::Pbind | Head::Prest) && matches!(n.lit, Lit::Str(_))
}

/// The names a pattern binds, sorted (`Node::bound_names`).
fn pattern_names(n: &Node) -> Vec<String> {
    let mut names = Vec::new();
    n.bound_names(&mut |name, _| names.push(name.to_string()));
    names.sort();
    names
}

/// E0238's help for a name bound twice in one pattern.
const PATTERN_HELP: &str = "give each position a name of its own; in a `match`, a guard compares two positions: `[a, b] when a == b`";

impl Resolver<'_> {
    /// Always binds a new name in the current block (or reuses the block's
    /// own non-constant binding of that name).
    fn bind_fresh(&mut self, name: &str, pos: Pos) -> Option<Binding> {
        if let Some(b) = self.cur_block().names.get(name)
            && !b.constant
            && !b.module
        {
            return Some(*b);
        }
        if !self.binds_fresh(name, pos, false) {
            return None;
        }
        Some(self.bind_here(name, pos))
    }

    /// Rewrites the names of a pattern into `(local n)`/`(global n)`
    /// references. Alternatives must bind the same names (03, E0216); the
    /// first alternative binds and the others reuse its slots. A name bound
    /// twice in one pattern is bound twice (03, E0238; D183).
    pub(super) fn bind_pattern(&mut self, n: &Node, mode: Mode) -> Node {
        let outer = std::mem::take(&mut self.pattern_bound);
        let out = self.bind_pat(n, mode, &mut HashSet::new());
        self.pattern_bound = outer;
        out
    }

    fn bind_pat(&mut self, n: &Node, mode: Mode, seen: &mut HashSet<String>) -> Node {
        match n.head {
            Head::Pbind | Head::Prest => {
                if !binds(n) {
                    return n.clone();
                }
                let name = lit_str(n);
                if !seen.insert(name.to_string()) {
                    let mut e = name_error("E0238", n.pos, name).with_help(PATTERN_HELP);
                    e.notes
                        .push(format!("note: `{name}` is already bound in this pattern"));
                    self.errs.push(e);
                    return n.clone();
                }
                // A later alternative binds the name an earlier one did:
                // the same binding, not a second one (D53 at the top level).
                let again = self.pattern_bound.contains(name);
                let b = match mode {
                    Mode::Assign if again => self.cur_block().names.get(name).copied(),
                    Mode::Assign => self.bind_new(name, n.pos, true),
                    Mode::Fresh => self.bind_fresh(name, n.pos),
                };
                self.pattern_bound.insert(name.to_string());
                match b {
                    Some(b) => Node::new(n.head, n.pos, vec![ref_node(n.pos, b)]),
                    None => n.clone(),
                }
            }
            Head::Palt => {
                self.dead_alternatives(n);
                let first = pattern_names(&n.kids[0]);
                if let Some(alt) = n.kids[1..].iter().find(|a| pattern_names(a) != first) {
                    self.errs.push(error("E0216", alt.pos, vec![]));
                    // Bind every alternative's names anyway, so their uses
                    // are not reported again as undefined (08).
                    for alt in &n.kids {
                        for name in pattern_names(alt) {
                            if seen.insert(name.clone()) {
                                match mode {
                                    Mode::Assign => self.bind_new(&name, alt.pos, true),
                                    Mode::Fresh => self.bind_fresh(&name, alt.pos),
                                };
                            }
                        }
                    }
                    return n.clone();
                }
                // Each alternative binds the same names once; start every
                // alternative from the names seen before the `|`, by
                // taking out what the one before added (FE75).
                let added: Vec<&String> = first.iter().filter(|n| !seen.contains(*n)).collect();
                let mut kids = Vec::with_capacity(n.kids.len());
                for alt in &n.kids {
                    kids.push(self.bind_pat(alt, mode, seen));
                    for name in &added {
                        seen.remove(*name);
                    }
                }
                seen.extend(first);
                Node::new(Head::Palt, n.pos, kids)
            }
            _ => {
                let kids = n
                    .kids
                    .iter()
                    .map(|k| self.bind_pat(k, mode, seen))
                    .collect();
                Node::with_lit(n.head, n.pos, n.lit.clone(), kids)
            }
        }
    }

    /// Resolves `(match subject (arm pat guard body)…)`: each arm is its
    /// own block scope whose pattern names are fresh bindings. The body's
    /// statements share that block, so the arm may rebind its names like a
    /// `for` body (03). An arm after one that matches everything without
    /// a guard never runs: E0235 (FE25).
    pub(super) fn match_expr(&mut self, n: &Node) -> Node {
        let mut kids = vec![self.walk(&n.kids[0])];
        let arms = &n.kids[1..];
        if let Some(i) = arms[..arms.len().saturating_sub(1)]
            .iter()
            .position(|a| a.kids[1].head == Head::Nil && matches_all(&a.kids[0]))
        {
            let prev = i.checked_sub(1).map(|j| &arms[j]);
            self.errs
                .push(self.unreachable_after(&arms[i].kids[0], prev));
        }
        self.covered_arms(arms);
        for arm in arms {
            if arm.kids[0].head == Head::Pbind {
                let at = arm.kids[0].pos;
                self.catch_all.insert((at.line, at.col));
            }
            let body = &arm.kids[2];
            self.push_block(body, false);
            self.cur_block().made = Made::Arm;
            self.guarded = arm.kids[1].head != Head::Nil;
            let pat = self.bind_pattern(&arm.kids[0], Mode::Fresh);
            self.guarded = false;
            let guard = self.walk(&arm.kids[1]);
            let body = if body.head == Head::Do {
                let stmts = body.kids.iter().map(|k| self.stmt(k)).collect();
                let mut d = Node::new(Head::Do, body.pos, stmts);
                d.off = body.off;
                d.end = body.end;
                d
            } else {
                self.walk(body)
            };
            self.pop_block(false);
            kids.push(Node::new(Head::Arm, arm.pos, vec![pat, guard, body]));
        }
        Node::new(Head::Match, n.pos, kids)
    }

    /// E0235 at the arm pattern that matches everything. Indented under
    /// the arm before (`prev`), it was most likely a lambda statement in
    /// that arm's body; a bare name that is also a visible variable was
    /// most likely meant to compare with it.
    fn unreachable_after(&self, pat: &Node, prev: Option<&Node>) -> Diag {
        let name = lit_str(pat);
        let what = "matches everything, so the arms after it never run";
        let e = error("E0235", pat.pos, vec![Arg::Str(what.into())]).span(rune_len(name).max(1));
        let prev_pat = prev.map(|a| &a.kids[0]);
        if prev_pat.is_some_and(|p| pat.pos.line > p.pos.line && pat.pos.col > p.pos.col) {
            return e.with_help(
                "a line of the form `pattern =>` starts a new arm; a lambda as the value of the arm above goes in parentheses: `(y => y + 1)`",
            );
        }
        // `1 => y => y + 1`: `y =>` was read as the next arm, so the arm
        // before it is empty (FE25, D121).
        if pat.head == Head::Pbind
            && prev.is_some_and(|a| a.kids[2].kids.is_empty() && a.kids[0].pos.line == pat.pos.line)
        {
            return e
                .with_help("a lambda as an arm's value goes in parentheses: `1 => (y => y + 1)`");
        }
        if pat.head != Head::Pbind {
            return e;
        }
        let visible = self.fns.iter().any(|f| f.innermost(name).is_some())
            || self.file_var_pos.contains_key(name);
        if !visible {
            return e;
        }
        e.with_help(&format!(
            "a name in a pattern binds a new name, so `{name}` here is not the variable; compare with a guard: `v when v == {name} =>`"
        ))
    }
}

impl Resolver<'_> {
    /// E0241 at an alternative an earlier one of the same `|` covers
    /// (D112): one after an alternative that matches everything, the same
    /// alternative written again, or one whose every value an earlier one
    /// matches.
    fn dead_alternatives(&mut self, alt: &Node) {
        // Under a guard, alternatives that bind names are tried one by
        // one with the guard (D131), so an earlier one covers nothing.
        // Those that bind none are matched once, guard or not (D189).
        if self.guarded && !pattern_names(&alt.kids[0]).is_empty() {
            return;
        }
        let mut seen = Seen::default();
        for a in &alt.kids {
            let Some(by) = seen.first_cover(a) else {
                seen.add(a);
                continue;
            };
            let what = if matches_all(by) {
                "an alternative before it matches everything"
            } else if by.to_string() == a.to_string() || (is_literal(by) && is_literal(a)) {
                "it repeats an alternative before it"
            } else {
                "an alternative before it matches all it matches"
            };
            self.errs
                .push(error("E0241", a.pos, vec![Arg::Str(what.into())]));
            return;
        }
    }

    /// E0235 at an arm an earlier arm without a guard covers (D112): it
    /// never runs. A literal arm after the same literal names that arm's
    /// line (D51), so does any other. An arm after one that matches
    /// everything is reported there instead (`unreachable_after`). An arm
    /// of alternatives only some of which are covered keeps the others:
    /// E0241 at the first covered one, wherever in the pattern its `|`
    /// stands (D189).
    fn covered_arms(&mut self, arms: &[Node]) {
        // the patterns of the earlier arms without a guard
        let mut earlier = Seen::default();
        for arm in arms {
            let pat = &arm.kids[0];
            let found = earlier.first_cover(pat);
            let dead = match found {
                Some(_) => None,
                None => dead_alternative(&earlier, pat),
            };
            if arm.kids[1].head == Head::Nil {
                earlier.add(pat);
            }
            if let Some(by) = found {
                if matches_all(by) {
                    continue; // reported at the arm that matches everything
                }
                let line = by.pos.line;
                let what = if is_literal(pat) && is_literal(by) {
                    format!("never runs: the arm on line {line} matches the same literal first")
                } else {
                    format!("never runs: the arm on line {line} matches all it matches first")
                };
                // Two arms for the same values: one of them goes. A wider
                // arm before a narrower one: the narrower goes first
                // (FE89).
                let help = if covers(pat, by) {
                    "remove one of the two arms, or join their bodies in one".to_string()
                } else {
                    format!(
                        "move this arm above line {line}: the arm there matches everything this one does and more, so the narrower one goes first"
                    )
                };
                self.errs
                    .push(error("E0235", pat.pos, vec![Arg::Str(what)]).with_help(&help));
                continue;
            }
            if let Some((a, line)) = dead {
                let what = format!("the arm on line {line} matches all it matches first");
                self.errs.push(error("E0241", a.pos, vec![Arg::Str(what)]));
            }
        }
    }
}

/// The first alternative of `pat`, at any depth, that one of `earlier`
/// leaves nothing for, and that pattern's line: `pat` with that
/// alternative taken is covered (D189). In `("GET" | "HEAD", "/")`
/// after `("GET", "/")` that is `"GET"`.
fn dead_alternative<'p>(earlier: &Seen, pat: &'p Node) -> Option<(&'p Node, u32)> {
    let mut paths = Vec::new();
    alternatives(pat, &mut Vec::new(), &mut paths);
    paths.iter().find_map(|path| {
        let (taken, alt) = take(pat, path);
        Some((alt, earlier.first_cover(&taken)?.pos.line))
    })
}

/// The way to each alternative in `p`, as the kids to go through, in
/// the order written (an alternative before the ones inside it).
fn alternatives(p: &Node, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, kid) in p.kids.iter().enumerate() {
        path.push(i);
        if p.head == Head::Palt {
            out.push(path.clone());
        }
        alternatives(kid, path, out);
        path.pop();
    }
}

/// `p` with each `|` on `path` replaced by the alternative the path
/// goes through, and the alternative the path ends at.
fn take<'p>(p: &'p Node, path: &[usize]) -> (Node, &'p Node) {
    let Some((&i, rest)) = path.split_first() else {
        return (p.clone(), p);
    };
    let (kid, alt) = take(&p.kids[i], rest);
    if p.head == Head::Palt {
        return (kid, alt);
    }
    let mut kids = p.kids.clone();
    kids[i] = kid;
    (Node::with_lit(p.head, p.pos, p.lit.clone(), kids), alt)
}

/// The patterns that came before, to find the first that covers a later
/// one without asking each (FE84, FE88, FE93, FE100). A pattern is
/// filed under a group of keys, each what stands at a place, such that
/// whatever the pattern covers has one of them (`group`): a literal
/// under itself; a tuple, tag, list or map pattern under its own shape
/// (`shape_keys`) or under the group of one of its parts, whichever
/// fewest earlier patterns were filed under, so arms that share a shape
/// and a part (`('op, 1, x)`, `('op, 2, x)`) are told apart by another;
/// alternatives under the groups of all of them. A later pattern is
/// looked up by the keys it has with the first of each of its
/// alternatives taken (`first_keys`): what covers it covers that too.
/// Only a pattern that matches everything (`_`, a name, alternatives
/// with one of those) has no group, and the first such covers whatever
/// comes after it.
#[derive(Default)]
struct Seen<'a> {
    pats: Vec<&'a Node>,
    /// The patterns filed under each key, in the order added.
    filed: std::collections::HashMap<String, Vec<usize>>,
    /// The first pattern that matches everything.
    everything: Option<usize>,
}

impl<'a> Seen<'a> {
    fn add(&mut self, p: &'a Node) {
        let i = self.pats.len();
        self.pats.push(p);
        let filed = &self.filed;
        let cost = |keys: &[String]| -> usize {
            keys.iter().map(|k| filed.get(k).map_or(0, Vec::len)).sum()
        };
        match group(p, &mut String::new(), &cost) {
            Some(keys) => {
                for k in keys {
                    self.filed.entry(k).or_default().push(i);
                }
            }
            None => {
                self.everything.get_or_insert(i);
            }
        }
    }

    /// The first pattern added that covers `b` (`covers`).
    fn first_cover(&self, b: &Node) -> Option<&'a Node> {
        let mut best = self.everything;
        let mut ask = |from: &[usize]| {
            let found = from
                .iter()
                .copied()
                .take_while(|i| best.is_none_or(|l| *i < l))
                .find(|i| covers(self.pats[*i], b));
            best = found.or(best);
        };
        let mut keys = Vec::new();
        first_keys(b, &mut String::new(), &mut keys);
        for k in &keys {
            if let Some(from) = self.filed.get(k) {
                ask(from);
            }
        }
        best.map(|i| self.pats[i])
    }
}

/// For each of `pats`, the index of the first earlier one that covers
/// it: as `Seen` finds it, and as asking every earlier one does.
#[cfg(test)]
pub(super) fn first_covers(pats: &[&Node]) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let mut seen = Seen::default();
    let mut found = Vec::new();
    for p in pats {
        let by = seen.first_cover(p);
        found.push(by.map(|by| pats.iter().position(|q| std::ptr::eq(*q, by)).unwrap()));
        seen.add(p);
    }
    let asked = (0..pats.len())
        .map(|i| (0..i).find(|j| covers(pats[*j], pats[i])))
        .collect();
    (found, asked)
}

/// One step into a tuple, tag, list or map pattern, as `group` and
/// `first_keys` write it: the shape and the place of the part. A list's
/// length is left out, since an open list pattern covers longer ones.
fn step(p: &Node, at: usize, kid: &Node, place: &mut String) {
    use std::fmt::Write;
    let _ = match p.head {
        Head::Ptuple => write!(place, "t{}.{at}/", p.kids.len()),
        Head::Ptag => write!(place, "g{}.{}.{at}/", lit_str(p), p.kids.len()),
        Head::Plist => write!(place, "l{at}/"),
        _ => write!(place, "m{:?}/", key(kid)),
    };
}

/// The parts of a tuple, tag, list or map pattern, a map entry as the
/// pattern of its value; nothing for another pattern.
fn part_kids(p: &Node) -> impl Iterator<Item = (usize, &Node, &Node)> {
    let kids = match p.head {
        Head::Ptuple | Head::Ptag => &p.kids[..],
        Head::Plist | Head::Pmap => split_rest(p).0,
        _ => &[],
    };
    let entry = p.head == Head::Pmap;
    kids.iter()
        .enumerate()
        .map(move |(i, k)| (i, k, if entry { &k.kids[0] } else { k }))
}

/// The keys of the shape of a tuple, tag, list or map pattern standing
/// at `place`, added to `out`; none for another pattern. With `has`,
/// every key the pattern has; without, the keys to file it under as one
/// that covers: each alone is a key that whatever pattern of a shape it
/// covers has (`covers`).
///
/// - A tuple or a tag value covers ones of its count (and name).
/// - A closed list covers closed ones of its length, an open one of `k`
///   items any of `k` items or more: a list has "at least `j`" for each
///   `j` up to its length, and its length when closed.
/// - A closed map covers closed ones with its keys (a key is written
///   once, E0113); an open one covers any with its keys, so any that
///   has one of them, and `{...}` any map.
fn shape_keys(p: &Node, place: &str, has: bool, out: &mut Vec<String>) {
    match p.head {
        Head::Ptuple => out.push(format!("{place}#t{}", p.kids.len())),
        Head::Ptag => out.push(format!("{place}#g{}.{}", lit_str(p), p.kids.len())),
        Head::Plist => {
            let (items, open) = split_rest(p);
            let n = items.len();
            if has {
                out.extend((0..=n).map(|k| format!("{place}#l>{k}")));
            } else if open {
                out.push(format!("{place}#l>{n}"));
            }
            if !open {
                out.push(format!("{place}#l={n}"));
            }
        }
        Head::Pmap => {
            let (items, open) = split_rest(p);
            if has || (open && items.is_empty()) {
                out.push(format!("{place}#m"));
            }
            if has || open {
                out.extend(items.iter().map(|e| format!("{place}#m?{:?}", key(e))));
            }
            if !open {
                let mut keys: Vec<_> = items.iter().map(key).collect();
                keys.sort_unstable();
                out.push(format!("{place}#m={keys:?}"));
            }
        }
        _ => {}
    }
}

/// A group of keys for `p`, standing at `place`: whatever pattern
/// without alternatives `p` covers has one of them among its own keys
/// (`first_keys`). A literal is its own key; alternatives have the
/// groups of all of them together, as one of them covers; a tuple, tag,
/// list or map pattern has a key of its shape (`shape_keys`) or the
/// group of a part, since what it covers has that shape and a part
/// there that the part covers: the cheapest by `cost`, the first of
/// those. `None` when there is no such group: `_`, a name, alternatives
/// one of which has none; those match everything.
fn group(p: &Node, place: &mut String, cost: &dyn Fn(&[String]) -> usize) -> Option<Vec<String>> {
    if is_literal(p) {
        return Some(vec![format!("{place}{}", literal_key(p))]);
    }
    if p.head == Head::Palt {
        let mut all = Vec::new();
        for alt in &p.kids {
            all.extend(group(alt, place, cost)?);
        }
        all.sort_unstable();
        all.dedup();
        return Some(all);
    }
    let mut best: Option<(usize, Vec<String>)> = None;
    let mut offer = |keys: Vec<String>| {
        let c = cost(&keys);
        if best.as_ref().is_none_or(|(least, _)| c < *least) {
            best = Some((c, keys));
        }
    };
    for (i, kid, part) in part_kids(p) {
        let len = place.len();
        step(p, i, kid, place);
        if let Some(keys) = group(part, place, cost) {
            offer(keys);
        }
        place.truncate(len);
    }
    // its own shape last: a part as cheap tells more arms apart
    let mut own = Vec::new();
    shape_keys(p, place, false, &mut own);
    for key in own {
        offer(vec![key]);
    }
    best.map(|(_, keys)| keys)
}

/// The keys of `b` with the first of each of its alternatives taken:
/// every literal in it and the shape of every tuple, tag, list and map
/// in it, as where it stands and what it is (`group` writes them the
/// same way). A pattern that covers `b` covers that pattern too, so one
/// filed under a group is found by one of these.
fn first_keys(b: &Node, place: &mut String, out: &mut Vec<String>) {
    let mut b = b;
    while b.head == Head::Palt {
        b = &b.kids[0];
    }
    if is_literal(b) {
        out.push(format!("{place}{}", literal_key(b)));
        return;
    }
    shape_keys(b, place, true, out);
    for (i, kid, part) in part_kids(b) {
        let len = place.len();
        step(b, i, kid, place);
        first_keys(part, place, out);
        place.truncate(len);
    }
}

/// Whether every value `b` matches, `a` matches too (D112), seen from the
/// patterns alone: `_` or a name covers anything; a literal an equal
/// literal; a tuple, a tag value, a list or a map one of the same shape
/// whose parts it covers (a list or map pattern opened with `...` covers
/// longer lists, or maps with more keys); `a | b` when one alternative
/// does; and a pattern covers alternatives when it covers each. Several
/// patterns that together cover one are not looked at.
fn covers(a: &Node, b: &Node) -> bool {
    if b.head == Head::Palt {
        return b.kids.iter().all(|x| covers(a, x));
    }
    match a.head {
        Head::Pwild | Head::Pbind => true,
        Head::Palt => a.kids.iter().any(|x| covers(x, b)),
        Head::Plit | Head::Pnil | Head::Psym => is_literal(b) && literal_key(a) == literal_key(b),
        Head::Ptuple => b.head == Head::Ptuple && all_cover(&a.kids, &b.kids),
        Head::Ptag => {
            b.head == Head::Ptag && lit_str(a) == lit_str(b) && all_cover(&a.kids, &b.kids)
        }
        Head::Plist => b.head == Head::Plist && list_covers(a, b),
        Head::Pmap => b.head == Head::Pmap && map_covers(a, b),
        _ => false,
    }
}

/// Patterns of the same count, each covering its place.
fn all_cover(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| covers(x, y))
}

/// A map pattern entry's key as written (a string or, not valid UTF-8,
/// its bytes).
fn key(e: &Node) -> Option<&[u8]> {
    match &e.lit {
        Lit::Str(s) => Some(s.as_bytes()),
        Lit::Bytes(b) => Some(b),
        _ => None,
    }
}

/// A pattern's items and whether it ends in `...` (a list or a map).
fn split_rest(p: &Node) -> (&[Node], bool) {
    match p.kids.split_last() {
        Some((last, items)) if last.head == Head::Prest => (items, true),
        _ => (&p.kids[..], false),
    }
}

/// A closed list pattern covers one of the same length; an open one with
/// `k` items covers any whose first `k` items it covers (so at least that
/// many), open or not.
fn list_covers(a: &Node, b: &Node) -> bool {
    let ((ai, ar), (bi, br)) = (split_rest(a), split_rest(b));
    if !ar {
        return !br && all_cover(ai, bi);
    }
    bi.len() >= ai.len() && all_cover(ai, &bi[..ai.len()])
}

/// A closed map pattern covers a closed one with the same keys; an open
/// one covers any (open or closed) that has its keys; the values of its
/// keys covering in each case. A closed one never covers an open one.
fn map_covers(a: &Node, b: &Node) -> bool {
    let ((ai, ar), (bi, br)) = (split_rest(a), split_rest(b));
    if !ar && (br || ai.len() != bi.len()) {
        return false;
    }
    ai.iter().all(|e| {
        bi.iter()
            .find(|f| key(f) == key(e))
            .is_some_and(|f| covers(&e.kids[0], &f.kids[0]))
    })
}

/// What a literal pattern matches, as a key: a number by its value (an
/// int and the float of the same value are one, and so are 0.0 and
/// -0.0), anything else as it is written.
fn literal_key(p: &Node) -> String {
    match &p.lit {
        Lit::Int(i) => format!("n{i}"),
        Lit::Float(f) if f.fract() == 0.0 && f.abs() < 9.0e18 => format!("n{}", *f as i64),
        Lit::Float(f) => format!("n{f:?}"),
        _ => p.to_string(),
    }
}

/// A literal pattern: a number, string, duration, `true`/`false`, `nil`,
/// or a symbol (a bare tag).
fn is_literal(p: &Node) -> bool {
    matches!(p.head, Head::Plit | Head::Pnil | Head::Psym)
}

/// A pattern that every value matches: `_`, a bare name, or alternatives
/// one of which is such.
fn matches_all(p: &Node) -> bool {
    match p.head {
        Head::Pwild | Head::Pbind => true,
        Head::Palt => p.kids.iter().any(matches_all),
        _ => false,
    }
}
