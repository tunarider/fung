//! When a function's locals hand over and let go of their values (03: 값의
//! 수명, P9, VM19, VM23). The compiler only looks the answers up, by node
//! number (`Node::id`):
//!
//! - which reads of locals are their last: they compile to MOVELOCAL,
//!   which hands the value over and empties the slot, so a callee that
//!   gets the only reference can change a map or list in place
//!   (`Rc::make_mut`) instead of copying it;
//! - which slots to let go (CLEARLOCAL) once a block's statement is done,
//!   as a branch starts (an `if`'s, a default's, an `and`'s or `or`'s right
//!   side, a `match` arm's body once its pattern and guard passed), and
//!   right after a CLOSURE whose capture was a slot's last read;
//! - which always-matching `name =>` arms move the subject into the name.
//!
//! Two walks find them. The language has no loops (repetition is
//! recursion, and a `for` body is a function), so every path through a
//! frame's code goes forward through choices.
//!
//! The first walks back in evaluation order and keeps the slots read
//! after the point it is at (liveness). A `(local i)` whose slot is not
//! among them is a last read; a capture likewise, but a capture copies,
//! so its slot is let go after the CLOSURE. An assignment, and a match
//! arm's pattern, writes its slots: what was read before is not read
//! after (a slot is reused by the names of sibling blocks, and the write
//! tells them apart). At a choice each branch is walked back from the
//! same point; the slots read from the choice on but not from a branch's
//! start are the ones that branch lets go as it starts. A match's
//! subject and guards are compiled more than once, so their reads copy
//! and record nothing. The walk changes one live set in place and undoes
//! a branch's changes before the next (a log), so its cost follows the
//! size of the code, not the code times the live slots (VM24).
//!
//! The second walks forward in the order the compiler emits code and
//! carries the slots known dead but not yet let go: those a path drops
//! where no code runs (the skipped side of a condition's `and`/`or`, an
//! `if` statement without `else`) and those a failed arm's pattern or
//! guard left bound (VM14). The next place that lets go takes them too.
//! A store takes its slots out: a value stored and never read is kept
//! until the frame returns (03), and one read later is live again. A
//! branch that ends the frame (in tail position, or a `return`) and only
//! reads names and builds values lets go of nothing, nor does a function
//! value that is returned at once: the return does, and nothing in
//! between could see the values go (`sees`, D182). Anything else may: a
//! call (a callee changing a value in place, a wait on a channel it
//! holds), and an operator, which changes in place a string or a list it
//! alone holds (VM60).
//!
//! Where unsure the analysis keeps a value rather than let it go: a
//! slot is let go only where no path reads it before writing it again.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::m4::always_matches;
use super::{
    Logic, is_if_without_else, is_not_of_bool, is_statement, lit_index, lit_str, local_reads, logic,
};
use crate::tree::{CaptureKind, Head, Lit, Node};

/// What the walks learn about one frame's code, by node number.
#[derive(Default, Debug)]
pub(super) struct Lives {
    /// The reads of locals that are their last: MOVELOCAL.
    pub moves: HashSet<u32>,
    /// The slots to let go once a block's statement is done.
    pub after: HashMap<u32, Vec<usize>>,
    /// The slots to let go as a branch starts, by the branch's node: an
    /// `if`'s `then` or `else` node (also the right side of `and`/`or`),
    /// a default's right side, a match arm's body; and for the path on which
    /// a default's left side's value is kept, the left side. Each is a child
    /// of its choice in its own place, so no two branches share a key.
    pub entry: HashMap<u32, Vec<usize>>,
    /// The slots to let go right after a CLOSURE, by the `fn` node: its
    /// capture was their last read.
    pub closure: HashMap<u32, Vec<usize>>,
    /// The always-matching `name =>` arms that move the subject, a local
    /// nothing reads after, into the name.
    pub subject_moves: HashSet<u32>,
    /// The slots a function lets go as its body starts: what a default
    /// read last on a path that skipped later defaults. Both a call that
    /// ran the defaults and one that gave every argument pass there
    /// (VM39, VM48).
    pub at_body: Vec<usize>,
}

/// The lifetimes in `body`, a function's body or a program's. `tail` says
/// whether the body's value is returned (a function's).
pub(super) fn lives(body: &Node, tail: bool) -> Lives {
    let mut back = Back::new();
    back.walk(body);
    let mut fwd = Fwd::new(&mut back);
    fwd.expr(body, tail);
    fwd.out
}

/// The lifetimes in a function: its `defaults` (`(parameter, default)`,
/// in order), each run only when its parameter was not given, then its
/// `body`. A parameter's type is checked where it gets its value (at the
/// call, or right after its default's store, VM61), so no check reads a
/// slot later. A default is
/// a branch like an `if` without `else`: its names and its last reads
/// are let go as in the body (VM48), and what it read last is let go on
/// the path that skipped it at the next place that lets go, at the
/// latest as the body starts (`Lives::at_body`).
///
/// The body's end is the frame's end, also where the body is statements
/// whose values are discarded (a `for`'s, a `test` block's; VM71): the
/// frame returns right after the last one, so a branch there that only
/// reads and builds values lets go of nothing either.
pub(super) fn fn_lives(defaults: &[(usize, &Node)], body: &Node) -> Lives {
    let mut back = Back::new();
    back.walk(body);
    let mut skips = Vec::new();
    for &(slot, d) in defaults.iter().rev() {
        let mark = back.log.len();
        back.set(slot, false);
        back.walk(d);
        let at = back.delta(mark);
        back.undo(mark);
        let branch = |at: Delta| Branch {
            id: 0,
            start: at.clone(),
            at,
            quiet: false,
            read_first: Vec::new(),
        };
        let mut dead = back.join(vec![branch(at), branch(Delta::default())], &[]);
        let skipped = dead.pop().expect("the skipped path");
        // The default's own parameter is empty as it starts: nothing to
        // let go there.
        let ran: Vec<usize> = dead
            .pop()
            .expect("the default")
            .into_iter()
            .filter(|&s| s != slot)
            .collect();
        if !ran.is_empty() && d.id != 0 {
            back.deaths.insert(d.id, ran);
        }
        skips.push(skipped);
    }
    skips.reverse();
    let mut fwd = Fwd::new(&mut back);
    for (&(slot, d), skipped) in defaults.iter().zip(skips) {
        let before = fwd.pending.clone();
        fwd.enter(d.id, false, None);
        fwd.expr(d, false);
        fwd.pending.remove(&slot);
        let ran = std::mem::replace(&mut fwd.pending, before);
        fwd.pending.extend(skipped);
        fwd.meet(ran);
    }
    fwd.out.at_body = std::mem::take(&mut fwd.pending).into_iter().collect();
    fwd.expr(body, true);
    fwd.out
}

/// The slots that pattern or assignment target `n` writes.
fn written_slots(n: &Node, out: &mut BTreeSet<usize>) {
    if n.head == Head::Local {
        out.insert(lit_index(n));
    }
    for k in &n.kids {
        written_slots(k, out);
    }
}

fn written(n: &Node) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    written_slots(n, &mut out);
    out
}

/// The arms of a match that are compiled: up to the first that always
/// matches (VM10 c).
fn compiled_arms(n: &Node) -> &[Node] {
    let arms = &n.kids[1..];
    match arms.iter().position(always_matches) {
        Some(i) => &arms[..=i],
        None => arms,
    }
}

/// The backward walk: liveness, last reads, and what each branch lets go
/// as it starts.
struct Back {
    /// Whether each slot is read from the current point on.
    live: Vec<bool>,
    /// Each change to `live`, to undo a branch's.
    log: Vec<Change>,
    moves: HashSet<u32>,
    /// For each branch start, the slots read from its choice on and not
    /// from it: dead as it starts.
    deaths: HashMap<u32, Vec<usize>>,
    /// For each `fn` node, the slots whose last read is its capture.
    captures: HashMap<u32, Vec<usize>>,
    /// Whether each node's code may see a value go (`sees`).
    sees: HashMap<u32, bool>,
}

/// One change to the live set.
enum Change {
    /// A slot, and its value before.
    Slot(usize, bool),
    /// Every slot went dead at once (a `return`): the set before. Taking
    /// the set and putting it back cost nothing, whatever it holds (VM58).
    Kill(Vec<bool>),
}

/// How a stretch of code changed the live set: the slots it changed, with
/// their values now. `killed`: it ends in a `return` on every path, so
/// nothing after it is read from it; the slots are then all those live
/// where it starts (the others are dead there).
#[derive(Clone, Default)]
struct Delta {
    killed: bool,
    slots: HashMap<usize, bool>,
}

impl Delta {
    /// Whether slot `s` is live where the stretch starts, `after` being
    /// whether it is live after it.
    fn live(&self, s: usize, after: bool) -> bool {
        self.slots.get(&s).copied().unwrap_or(!self.killed && after)
    }
}

/// How one branch of a choice changed the live set: where its own code
/// starts (`at`) and where the branch begins, before its pattern and
/// guard (`start`).
struct Branch {
    id: u32,
    at: Delta,
    start: Delta,
    /// A branch that returns and only reads and builds values lets go
    /// of nothing as it starts (`Fwd::quiet`): what is dead there is not listed, save what
    /// the choice itself asks about (`join`'s `reads`).
    quiet: bool,
    /// Slots read on the way into the branch, after the choice (a match
    /// arm's guard) and not in it: dead as it starts too.
    read_first: Vec<usize>,
}

impl Back {
    fn new() -> Back {
        Back {
            live: Vec::new(),
            log: Vec::new(),
            moves: HashSet::new(),
            deaths: HashMap::new(),
            captures: HashMap::new(),
            sees: HashMap::new(),
        }
    }

    fn get(&self, s: usize) -> bool {
        self.live.get(s).copied().unwrap_or(false)
    }

    fn set(&mut self, s: usize, on: bool) {
        if s >= self.live.len() {
            if !on {
                return;
            }
            self.live.resize(s + 1, false);
        }
        if self.live[s] != on {
            self.log.push(Change::Slot(s, self.live[s]));
            self.live[s] = on;
        }
    }

    /// Nothing is read from here on (a `return`): every slot is dead.
    fn kill_all(&mut self) {
        let before = std::mem::take(&mut self.live);
        self.log.push(Change::Kill(before));
    }

    /// How the live set changed since log position `mark`.
    fn delta(&self, mark: usize) -> Delta {
        let log = &self.log[mark..];
        // after the last kill, the slots live now are those set since
        if let Some(k) = log.iter().rposition(|c| matches!(c, Change::Kill(_))) {
            let slots = log[k + 1..]
                .iter()
                .filter_map(|c| match c {
                    Change::Slot(s, _) if self.get(*s) => Some((*s, true)),
                    _ => None,
                })
                .collect();
            return Delta {
                killed: true,
                slots,
            };
        }
        let mut was: HashMap<usize, bool> = HashMap::new();
        for c in log {
            if let Change::Slot(s, before) = c {
                was.entry(*s).or_insert(*before);
            }
        }
        let slots = was
            .into_iter()
            .filter(|&(s, before)| self.get(s) != before)
            .map(|(s, _)| (s, self.get(s)))
            .collect();
        Delta {
            killed: false,
            slots,
        }
    }

    fn undo(&mut self, mark: usize) {
        while self.log.len() > mark {
            match self.log.pop().expect("a logged change") {
                Change::Slot(s, before) => self.live[s] = before,
                Change::Kill(before) => self.live = before,
            }
        }
    }

    /// A read that copies and records nothing: a match's subject and
    /// guards, which are compiled more than once.
    fn copy_reads(&mut self, n: &Node) {
        let mut slots = BTreeSet::new();
        local_reads(n, &mut slots);
        for s in slots {
            self.set(s, true);
        }
    }

    /// Walks `n` back: from the live set after it to the one before it.
    fn walk(&mut self, n: &Node) {
        match n.head {
            Head::Local => {
                let s = lit_index(n);
                if !self.get(s) {
                    if n.id != 0 {
                        self.moves.insert(n.id);
                    }
                    self.set(s, true);
                }
            }
            // A function value copies what it captures; its body is its
            // own frame's.
            Head::Fn => {
                let Lit::Fn(info) = &n.lit else { return };
                let mut last = Vec::new();
                for c in &info.captures {
                    if c.kind == CaptureKind::Local && !self.get(c.index) {
                        last.push(c.index);
                        self.set(c.index, true);
                    }
                }
                if !last.is_empty() && n.id != 0 {
                    last.sort_unstable();
                    last.dedup();
                    self.captures.insert(n.id, last);
                }
            }
            // The value is computed, then stored: the target's slots are
            // not read again before the store.
            Head::Let => {
                for s in written(&n.kids[0]) {
                    self.set(s, false);
                }
                self.walk(&n.kids[1]);
            }
            Head::Import => {}
            // A `test` block is top level only (E0114): it holds no slot
            // of this frame.
            Head::Test => {}
            Head::If | Head::Then => {
                self.choice(&[&n.kids[1], &n.kids[2]], &[n.kids[1].id, n.kids[2].id]);
                self.walk(&n.kids[0]);
            }
            // The left side's value is kept, or the right side runs.
            Head::Coalesce => {
                let rhs = &n.kids[1];
                let mut branches = Vec::new();
                let mark = self.log.len();
                branches.push(Branch {
                    id: n.kids[0].id,
                    at: Delta::default(),
                    start: Delta::default(),
                    quiet: false,
                    read_first: Vec::new(),
                });
                self.walk(rhs);
                let d = self.delta(mark);
                branches.push(Branch {
                    id: rhs.id,
                    at: d.clone(),
                    start: d,
                    quiet: self.quiet(rhs),
                    read_first: Vec::new(),
                });
                self.undo(mark);
                self.join(branches, &[]);
                self.walk(&n.kids[0]);
            }
            // Each compiled arm loads the subject, binds its pattern,
            // tests its guard and runs its body; no arm matching is an
            // error, so nothing follows that path.
            Head::Match => {
                let mut branches = Vec::new();
                for arm in compiled_arms(n) {
                    let mark = self.log.len();
                    self.walk(&arm.kids[2]);
                    let at = self.delta(mark);
                    // What the guard reads last (a name the pattern bound
                    // for it, say) is dead as the body starts.
                    let mut guard = BTreeSet::new();
                    local_reads(&arm.kids[1], &mut guard);
                    let read_first = guard.into_iter().filter(|&s| !self.get(s)).collect();
                    self.copy_reads(&arm.kids[1]);
                    for s in written(&arm.kids[0]) {
                        self.set(s, false);
                    }
                    let start = self.delta(mark);
                    self.undo(mark);
                    branches.push(Branch {
                        id: arm.kids[2].id,
                        at,
                        start,
                        quiet: self.quiet(&arm.kids[2]),
                        read_first,
                    });
                }
                let mut subject = BTreeSet::new();
                local_reads(&n.kids[0], &mut subject);
                let subject: Vec<usize> = subject.into_iter().collect();
                self.join(branches, &subject);
            }
            // A block's statements, last first.
            Head::Do => {
                for k in n.kids.iter().rev() {
                    self.walk(k);
                }
            }
            // Nothing follows a return on its path.
            Head::Return => {
                self.kill_all();
                self.walk(&n.kids[0]);
            }
            _ => {
                for k in n.kids.iter().rev() {
                    self.walk(k);
                }
            }
        }
    }

    /// Whether branch `n` returns and nothing in it could see a value
    /// go: `Fwd::quiet` is true of it wherever it stands.
    fn quiet(&mut self, n: &Node) -> bool {
        returns(n) && !sees(n, &mut self.sees)
    }

    /// The branches of an `if`: each walked back from the same point.
    fn choice(&mut self, kids: &[&Node], ids: &[u32]) {
        let mut branches = Vec::new();
        for (k, &id) in kids.iter().zip(ids) {
            let mark = self.log.len();
            self.walk(k);
            let d = self.delta(mark);
            self.undo(mark);
            branches.push(Branch {
                id,
                at: d.clone(),
                start: d,
                quiet: self.quiet(k),
                read_first: Vec::new(),
            });
        }
        self.join(branches, &[]);
    }

    /// Joins the branches of a choice: the live set before the choice
    /// holds what any branch reads from its start, and `reads` (read
    /// before the choice, on every path: a match's subject). A slot read
    /// from the choice on and not where a branch starts is dead there.
    /// The live set is the one after the choice when called.
    /// Returns what each branch lets go as it starts, in order.
    fn join(&mut self, branches: Vec<Branch>, reads: &[usize]) -> Vec<Vec<usize>> {
        // The branches after which the code goes on.
        let open = branches.iter().filter(|b| !b.start.killed).count();
        // Per slot a branch names: whether one is live there as it
        // begins, and how many open branches name it. The keys are
        // gathered once, not asked of every branch per key (VM58).
        let mut named: HashMap<usize, (bool, usize)> = HashMap::new();
        for b in &branches {
            for (&s, &on) in &b.start.slots {
                let e = named.entry(s).or_default();
                e.0 |= on;
                e.1 += usize::from(!b.start.killed);
            }
        }
        // Whether a slot is live before the choice: where a branch reads
        // it from its start; an open branch that does not name it reads
        // it if the code after the choice does. What is read before the
        // choice is live there whatever the branches do: arms that all
        // return kill every slot, and a subject read again after the
        // match must not be let go before it (VM37).
        let live = std::mem::take(&mut self.live);
        let before = |s: usize| {
            if reads.contains(&s) {
                return true;
            }
            let after = live.get(s).copied().unwrap_or(false);
            match named.get(&s) {
                Some(&(on, in_open)) => on || (in_open < open && after),
                None => open > 0 && after,
            }
        };
        let after = |s: usize| live.get(s).copied().unwrap_or(false);
        // The slots the branches or the choice name, in order.
        let mut keys: Vec<usize> = named.keys().copied().chain(reads.iter().copied()).collect();
        keys.sort_unstable();
        keys.dedup();
        // The slots read from the choice on and not after it.
        let gained: Vec<usize> = keys
            .iter()
            .copied()
            .filter(|&s| before(s) && !after(s))
            .collect();
        let mut found = Vec::new();
        for b in &branches {
            let mut dead: Vec<usize> = if !b.at.killed {
                let mut dead: Vec<usize> = gained
                    .iter()
                    .copied()
                    .filter(|s| !b.at.slots.contains_key(s))
                    .collect();
                dead.extend(
                    b.at.slots
                        .iter()
                        .filter(|&(&s, &on)| !on && before(s))
                        .map(|e| *e.0),
                );
                dead
            } else if b.quiet {
                // it lets go of nothing: only what the choice asks about
                reads
                    .iter()
                    .copied()
                    .filter(|&s| !b.at.live(s, false))
                    .collect()
            } else if open == 0 {
                // only a named slot is live before the choice
                keys.iter()
                    .copied()
                    .filter(|&s| before(s) && !b.at.live(s, false))
                    .collect()
            } else {
                // everything live before the choice that it does not read
                (0..live.len())
                    .filter(|&s| after(s))
                    .chain(gained.iter().copied())
                    .filter(|&s| before(s) && !b.at.live(s, false))
                    .collect()
            };
            dead.extend(&b.read_first);
            dead.sort_unstable();
            dead.dedup();
            found.push(dead);
        }
        for (b, dead) in branches.iter().zip(&found) {
            if !dead.is_empty() && b.id != 0 {
                self.deaths.insert(b.id, dead.clone());
            }
        }
        let now: Vec<(usize, bool)> = keys.iter().map(|&s| (s, before(s))).collect();
        self.live = live;
        if open == 0 {
            // every path returned: nothing but the named slots is live
            self.kill_all();
        }
        for (s, on) in now {
            self.set(s, on);
        }
        found
    }
}

/// Whether `n` ends in a `return`, as it is written.
fn returns(n: &Node) -> bool {
    match n.head {
        Head::Return => true,
        Head::Do => n.kids.last().is_some_and(returns),
        _ => false,
    }
}

/// Whether running `n` may see a value let go early, by an allow-list
/// of what cannot (D182): a read of a name, a literal, a function value
/// (its body runs elsewhere), and a tuple, a list, a map or a tag value
/// built of such, in a block, an `if`, a `then … else` or a `return`.
/// Everything else may: a call (a callee changing a value in place, a
/// wait on a channel it holds), and an operator, an interpolation or a
/// slice, which extend or cut in place what they alone hold (VM60). What
/// is not listed is on the safe side, so a new operation that changes in
/// place needs no thought here.
fn sees(n: &Node, memo: &mut HashMap<u32, bool>) -> bool {
    if let Some(&c) = memo.get(&n.id) {
        return c;
    }
    let c = match n.head {
        Head::Fn
        | Head::Local
        | Head::Global
        | Head::Captured
        | Head::Prelude
        | Head::SelfFn
        | Head::Int
        | Head::Float
        | Head::String
        | Head::Bool
        | Head::Nil
        | Head::Symbol
        | Head::Duration => false,
        Head::Tuple
        | Head::List
        | Head::Map
        | Head::Entry
        | Head::Tag
        | Head::Do
        | Head::Return
        | Head::If
        | Head::Then => n.kids.iter().any(|k| sees(k, memo)),
        _ => true,
    };
    if n.id != 0 {
        memo.insert(n.id, c);
    }
    c
}

/// The forward walk, in the order the compiler emits code: the slots
/// dead but not let go yet on the path (`pending`), let go at the next
/// statement end, branch start or capture.
struct Fwd<'a> {
    deaths: &'a HashMap<u32, Vec<usize>>,
    captures: &'a HashMap<u32, Vec<usize>>,
    pending: BTreeSet<usize>,
    out: Lives,
    /// Whether each node's code may see a value go (`sees`).
    sees: HashMap<u32, bool>,
}

impl<'a> Fwd<'a> {
    fn new(back: &'a mut Back) -> Fwd<'a> {
        Fwd {
            pending: BTreeSet::new(),
            out: Lives {
                moves: std::mem::take(&mut back.moves),
                ..Lives::default()
            },
            deaths: &back.deaths,
            captures: &back.captures,
            sees: HashMap::new(),
        }
    }

    fn deaths(&self, id: u32) -> &[usize] {
        self.deaths.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Whether branch `n` lets go of nothing as it starts: nothing in it
    /// could see a value go (`sees`), and the frame ends with it (in tail
    /// position, or a `return`), so no one could see the values go any
    /// sooner.
    fn quiet(&mut self, n: &Node, tail: bool) -> bool {
        (tail || returns(n)) && !sees(n, &mut self.sees)
    }

    /// A branch with code of its own starts: it lets go of what is dead
    /// there, save `kept` (moved instead). A `quiet` branch lets go of
    /// nothing: the frame's end does, and nothing sees the difference.
    fn enter(&mut self, id: u32, quiet: bool, kept: Option<usize>) {
        let mut go = std::mem::take(&mut self.pending);
        if quiet {
            return;
        }
        go.extend(self.deaths(id));
        if let Some(s) = kept {
            go.remove(&s);
        }
        if !go.is_empty() && id != 0 {
            self.out.entry.insert(id, go.into_iter().collect());
        }
    }

    /// A path that runs no code of its own (the skipped side of an
    /// `and`/`or` in a condition, the missing `else`): what is dead on
    /// it is let go at the next place that lets go.
    fn skip(&mut self, id: u32) {
        let dead = self.deaths(id).to_vec();
        self.pending.extend(dead);
    }

    fn store(&mut self, target: &Node) {
        for s in written(target) {
            self.pending.remove(&s);
        }
    }

    /// Ends statement `k` of a block.
    fn after(&mut self, k: &Node) {
        if !self.pending.is_empty() && k.id != 0 {
            let go = std::mem::take(&mut self.pending);
            self.out.after.insert(k.id, go.into_iter().collect());
        }
    }

    /// Two paths that meet: what either left pending is.
    fn meet(&mut self, other: BTreeSet<usize>) {
        self.pending.extend(other);
    }

    /// Like `Compiler::block`: only the last expression is in tail
    /// position.
    fn block(&mut self, n: &Node, tail: bool) {
        let last = n.kids.len().saturating_sub(1);
        for (i, k) in n.kids.iter().enumerate() {
            if is_statement(k) {
                match k.head {
                    Head::Let => {
                        self.expr(&k.kids[1], false);
                        self.store(&k.kids[0]);
                    }
                    Head::Import => self.store(k),
                    Head::Assert => self.expr(&k.kids[0], false),
                    _ => {}
                }
            } else if i < last && is_if_without_else(k) {
                self.if_stmt(k);
            } else {
                self.expr(k, tail && i == last);
            }
            if i < last {
                self.after(k);
            }
        }
    }

    /// Like `Compiler::expr`, for what lets go.
    fn expr(&mut self, n: &Node, tail: bool) {
        match n.head {
            Head::Do => self.block(n, tail),
            // A function value returned at once lets go of nothing: the
            // return does.
            Head::Fn if tail => {}
            Head::Fn => {
                if let Some(c) = self.captures.get(&n.id) {
                    self.out.closure.insert(n.id, c.clone());
                }
            }
            Head::If | Head::Then => {
                self.cond(&n.kids[0]);
                let before = self.pending.clone();
                let quiet = self.quiet(&n.kids[1], tail);
                self.enter(n.kids[1].id, quiet, None);
                self.expr(&n.kids[1], tail);
                let then = std::mem::replace(&mut self.pending, before);
                let quiet = self.quiet(&n.kids[2], tail);
                self.enter(n.kids[2].id, quiet, None);
                self.expr(&n.kids[2], tail);
                self.meet(then);
            }
            Head::Coalesce => {
                self.expr(&n.kids[0], false);
                let before = self.pending.clone();
                self.enter(n.kids[0].id, tail, None);
                let kept = std::mem::replace(&mut self.pending, before);
                let quiet = self.quiet(&n.kids[1], tail);
                self.enter(n.kids[1].id, quiet, None);
                self.expr(&n.kids[1], tail);
                self.meet(kept);
            }
            Head::Match => self.match_expr(n, tail),
            // The checked right side of an `and`/`or` is the value
            // itself: it returns, or tail calls, where the `and`/`or`
            // does (VM53).
            Head::Op if lit_str(n) == crate::tree::BOOL_CHECK => self.expr(&n.kids[0], tail),
            Head::Return => {
                self.expr(&n.kids[0], true);
                self.pending.clear();
            }
            _ => {
                for k in &n.kids {
                    self.expr(k, false);
                }
            }
        }
    }

    /// Like `Compiler::if_stmt`: the `else` runs no code.
    fn if_stmt(&mut self, k: &Node) {
        self.cond(&k.kids[0]);
        let before = self.pending.clone();
        let quiet = self.quiet(&k.kids[1], false);
        self.enter(k.kids[1].id, quiet, None);
        self.expr(&k.kids[1], false);
        let then = std::mem::replace(&mut self.pending, before);
        self.skip(k.kids[2].id);
        self.meet(then);
    }

    /// Like `Compiler::cond`: `and`/`or` jump instead of making a bool, so
    /// one of their two paths runs no code of its own.
    fn cond(&mut self, n: &Node) {
        match logic(n) {
            Some(Logic::And(a, b)) => {
                self.cond(a);
                let before = self.pending.clone();
                self.enter(n.kids[1].id, false, None);
                self.cond(b);
                let ran = std::mem::replace(&mut self.pending, before);
                self.skip(n.kids[2].id);
                self.meet(ran);
            }
            Some(Logic::Or(a, b)) => {
                self.cond(a);
                let before = self.pending.clone();
                self.skip(n.kids[1].id);
                let skipped = std::mem::replace(&mut self.pending, before);
                self.enter(n.kids[2].id, false, None);
                self.cond(b);
                self.meet(skipped);
            }
            None if n.head == Head::Op && lit_str(n) == crate::tree::BOOL_CHECK => {
                self.cond(&n.kids[0])
            }
            // `not e` of a bool `e` is `e` with the targets swapped: the
            // same code, so the same places let go (VM38).
            None if is_not_of_bool(n) => self.cond(&n.kids[0]),
            None => self.expr(n, false),
        }
    }

    /// Like `Compiler::match_expr`. An arm is reached when the arms
    /// before it failed; a failed arm may have bound its pattern before
    /// its guard failed, and those slots are read nowhere on (VM14).
    fn match_expr(&mut self, n: &Node, tail: bool) {
        let subject = &n.kids[0];
        let mut reached = std::mem::take(&mut self.pending);
        let mut ends = BTreeSet::new();
        for arm in compiled_arms(n) {
            let (pat, body) = (&arm.kids[0], &arm.kids[2]);
            let bound = written(pat);
            self.pending = reached.difference(&bound).copied().collect();
            // The last arm takes the subject when nothing reads it after.
            let mut kept = None;
            if always_matches(arm)
                && pat.head == Head::Pbind
                && subject.head == Head::Local
                && self.deaths(body.id).contains(&lit_index(subject))
            {
                self.out.subject_moves.insert(arm.id);
                kept = Some(lit_index(subject));
            }
            let quiet = self.quiet(body, tail);
            self.enter(body.id, quiet, kept);
            self.expr(body, tail);
            ends.append(&mut self.pending);
            reached.extend(bound);
        }
        self.pending = ends;
    }
}
