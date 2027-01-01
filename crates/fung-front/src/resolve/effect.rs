//! Which functions have no effect (D141): read from their bodies.
//!
//! The only hand-made mark is the spec's `pure` on a function written in
//! Rust (a native or a `_native.*` member); without it a native has an
//! effect. A function written in fung (the file's, a local one, a lambda
//! or anonymous `fn`, a partial application, the prelude's and the
//! standard modules' written in fung) has none when nothing its body
//! does has one: no call of a function with an effect or of a function
//! not known here, no `assert`, no `!` (it stops the program). A function
//! that calls a function it is given has no effect only when the one it
//! is given has none, so each function's summary is "pure if the
//! functions given at these parameters are" (`Purity`). A pure native
//! calls the arguments of its parameters typed `fn` (D175). Functions that call one another start as
//! pure and are worked out together, until nothing changes.
//!
//! A parameter the call leaves out has its default, which the source
//! shows as it shows an argument (FE91): `sorted_on(xs)` is the call
//! `sorted_on(xs, x => x)` is when that is the default. A default that
//! reads an earlier parameter is what the call gave that one.
//!
//! When unsure, a call has an effect: what can go wrong is a mistake not
//! caught (E0234 not raised), never good code refused.

use std::collections::{BTreeSet, HashMap};

use super::Resolver;
use super::call::Sig;
use super::value::{PureCall, known_type};
use crate::tree::{Head, Lit, Node};

/// Where a function's node is written: its key in the table of bodies.
pub(super) type FnKey = (u32, u32);

/// The key of the function node `n`.
pub(super) fn key(n: &Node) -> FnKey {
    (n.pos.line, n.pos.col)
}

/// A parameter: the function it is a parameter of (its body's key; none
/// for a function without a body here, one of the spec or of another
/// file) and its index.
pub(super) type Dep = (Option<FnKey>, usize);

/// A summary: `None` has an effect; `Some(ps)` has none when the
/// functions given at the parameters `ps` have none. They are the
/// function's own parameters and, for a function written inside another,
/// those of the functions around it that it caught (D169).
pub(super) type Purity = Option<BTreeSet<Dep>>;

/// Each function's defaults, by the key of its body: what the default of
/// the parameter at an index is.
pub(super) type Defaults = HashMap<FnKey, Vec<(usize, ArgVal)>>;

/// What the summaries are worked out from.
struct Cx<'a> {
    table: &'a HashMap<FnKey, Purity>,
    defaults: &'a Defaults,
}

/// What a call calls.
#[derive(Clone, Debug)]
pub(super) enum Callee {
    /// A function the call is sure to be: its parameters and summary.
    Known(Sig),
    /// A parameter of the function the call is in, or of one around it.
    Param(Dep),
    /// Anything else.
    Unknown,
}

/// What an argument is, as far as its function goes.
#[derive(Clone, Debug)]
pub(super) enum ArgVal {
    /// A function value the code shows.
    Fn(Callee),
    /// A parameter of the function the call is in, or of one around it.
    Param(Dep),
    /// A literal that is no function.
    Data,
    /// Anything else.
    Unknown,
}

/// One thing a body does that may have an effect.
#[derive(Clone, Debug)]
pub(super) enum Effect {
    /// An effect whatever the values (`assert`, `!`).
    Always,
    /// A call, its arguments by the callee's parameter index.
    Call(Callee, Vec<(usize, ArgVal)>),
}

/// A call that may be a statement: E0234 when it has no effect.
pub(super) struct Site {
    pub(super) at: (u32, u32),
    pub(super) call: Effect,
    pub(super) shown: PureCall,
}

/// The arguments `args` (as written; `got` resolved) by parameter index
/// of `sig`: positional ones in order (those past the fixed parameters
/// go to the rest one), named ones by name. After a spread the positions
/// are unknown: a spread gives any number of values, so every parameter
/// from its place on that no name gives is given a value not known here
/// (and not left to its default).
fn by_param(r: &mut Resolver<'_>, sig: &Sig, args: &[Node], got: &[Node]) -> Vec<(usize, ArgVal)> {
    let n = sig.params.len();
    let rest = n > 0 && sig.params[n - 1].rest;
    let fixed = if rest { n - 1 } else { n };
    let mut out = Vec::new();
    let mut i = 0;
    let mut spread = false;
    for (a, g) in args.iter().zip(got) {
        match a.head {
            Head::Spread => spread = true,
            Head::Named => {
                if let Some(j) = sig.params.iter().position(|p| p.name == super::lit_str(a)) {
                    out.push((j, r.arg_val(&a.kids[0], &g.kids[0])));
                }
            }
            _ if !spread => {
                let j = if i < fixed { i } else { fixed };
                if j < n {
                    out.push((j, r.arg_val(a, g)));
                }
                i += 1;
            }
            _ => {}
        }
    }
    if spread {
        for j in i.min(n)..n {
            if out.iter().all(|(k, _)| *k != j) {
                out.push((j, ArgVal::Unknown));
            }
        }
    }
    out
}

impl Resolver<'_> {
    /// The parameter `got` (a resolved read) is: a local slot below the
    /// parameter count of the function being resolved, or a value it
    /// caught that is a parameter of a function around it (D169).
    fn param_of(&self, got: &Node) -> Option<Dep> {
        let f = self.cur();
        if self.fns.len() < 2 {
            return None;
        }
        let Lit::Int(i) = got.lit else {
            return None;
        };
        let i = usize::try_from(i).ok()?;
        match got.head {
            Head::Local => (i < f.nparams).then_some((Some(f.key), i)),
            Head::Captured => f.cap_params.get(i).copied().flatten(),
            _ => None,
        }
    }

    /// What the argument `a` (as written; `got` resolved) is.
    pub(super) fn arg_val(&mut self, a: &Node, got: &Node) -> ArgVal {
        if let Some((_, sig)) = self.function_value(a, Some(got)) {
            return ArgVal::Fn(Callee::Known(sig));
        }
        if let Some(i) = self.param_of(got) {
            return ArgVal::Param(i);
        }
        match known_type(a) {
            Some("fn") | None => ArgVal::Unknown,
            Some(_) => ArgVal::Data,
        }
    }

    /// Notes a call: what the body around it does, and the call site for
    /// E0234. `n` as written, `kids` resolved; `wrong`: its arguments are
    /// an error already, so it is no E0234 too.
    pub(super) fn note_call(
        &mut self,
        n: &Node,
        kids: &[Node],
        known: Option<(String, Sig)>,
        wrong: bool,
    ) {
        let (call, shown) = match known {
            Some((name, sig)) => {
                let args = by_param(self, &sig, &n.kids[1..], &kids[1..]);
                // The underline starts where the callee is written. The
                // error shows the callee as written, its help the
                // function's own name (`s = sort; s(xs)`). A module's
                // member is shown as written in both: the name its
                // function has where it was made is not in this file
                // (`fx.sh` for `sh = pure_one`, FE87).
                let (shown, at) = match n.kids[0].head {
                    Head::Field => (
                        format!(
                            "{}.{}",
                            super::lit_str(&n.kids[0].kids[0]),
                            super::lit_str(&n.kids[0])
                        ),
                        n.kids[0].kids[0].pos,
                    ),
                    Head::Name => (super::lit_str(&n.kids[0]).to_string(), n.kids[0].pos),
                    _ => (name.clone(), n.kids[0].pos),
                };
                // a function made without a name is called by the name
                // that holds it
                let own = match n.kids[0].head {
                    Head::Field => shown.clone(),
                    _ if name == super::call::NAMELESS => shown.clone(),
                    _ => name,
                };
                // worked out with the bodies (`settle_effects`)
                let takes_fn = false;
                (
                    Effect::Call(Callee::Known(sig), args),
                    Some(PureCall {
                        shown,
                        own,
                        at,
                        takes_fn,
                        given: false,
                    }),
                )
            }
            None => match self.param_of(&kids[0]) {
                Some(i) => (Effect::Call(Callee::Param(i), Vec::new()), None),
                None => (Effect::Call(Callee::Unknown, Vec::new()), None),
            },
        };
        self.cur_mut().effects.push(call.clone());
        // a call whose arguments are wrong is that error, not also E0234
        if let Some(shown) = shown.filter(|_| !wrong) {
            self.sites.push(Site {
                at: (n.pos.line, n.pos.col),
                call,
                shown,
            });
        }
    }

    /// Notes something with an effect whatever the values in the body
    /// being resolved (`assert`, `!`).
    pub(super) fn note_effect(&mut self) {
        self.cur_mut().effects.push(Effect::Always);
    }

    /// Works out every body's summary and marks the calls with no effect
    /// for E0234 (`pure_calls`). Every body starts as pure; a body is
    /// worked out again only when a body it reads changed (a worklist), so
    /// an effect climbs a chain of calls in one pass. A summary only
    /// grows (more parameters, then an effect), so each body changes a
    /// bounded number of times.
    pub(super) fn settle_effects(&mut self) {
        let mut table: HashMap<FnKey, Purity> = self
            .bodies
            .keys()
            .map(|k| (*k, Some(BTreeSet::new())))
            .collect();
        // who reads whose summary
        let mut readers: HashMap<FnKey, Vec<FnKey>> = HashMap::new();
        for (k, effects) in &self.bodies {
            for e in effects {
                for read in reads(e, &self.defaults) {
                    if self.bodies.contains_key(&read) {
                        readers.entry(read).or_default().push(*k);
                    }
                }
            }
        }
        let mut todo: Vec<FnKey> = self.bodies.keys().copied().collect();
        let mut queued: std::collections::HashSet<FnKey> = todo.iter().copied().collect();
        while let Some(k) = todo.pop() {
            queued.remove(&k);
            let cx = Cx {
                table: &table,
                defaults: &self.defaults,
            };
            let got = summary_of(&self.bodies[&k], &cx);
            if table[&k] == got {
                continue;
            }
            table.insert(k, got);
            for r in readers.get(&k).into_iter().flatten() {
                if queued.insert(*r) {
                    todo.push(*r);
                }
            }
        }
        let cx = Cx {
            table: &table,
            defaults: &self.defaults,
        };
        for mut site in std::mem::take(&mut self.sites) {
            if eval(&site.call, &cx).is_some_and(|ps| ps.is_empty()) {
                // it calls a function it is given: its help points at
                // `each` (worked out from the body for the file's own)
                if let Effect::Call(Callee::Known(sig), args) = &site.call {
                    let calls = summary(sig, &table).unwrap_or_default();
                    site.shown.takes_fn = !calls.is_empty();
                    // whether the call wrote one of them, or left them
                    // to their defaults
                    site.shown.given = calls
                        .iter()
                        .any(|(owner, j)| *owner == sig.body && args.iter().any(|(i, _)| i == j));
                }
                self.pure_calls.insert(site.at, site.shown);
            }
        }
        self.purity = table;
    }

    /// `sig` with its summary filled from the bodies worked out here, for
    /// another file: whether pure, and the parameters it calls.
    pub(super) fn exported(&self, sig: &Sig) -> Sig {
        let mut out = sig.clone();
        if let Some(k) = sig.body {
            match self.purity.get(&k).cloned().flatten() {
                // a function another file sees is at the top level: it
                // has caught no parameter
                Some(ps) if ps.iter().all(|(owner, _)| *owner == Some(k)) => {
                    out.pure = true;
                    out.calls = ps.into_iter().map(|(_, i)| i).collect();
                    out.unset = self.unset(k);
                }
                _ => {
                    out.pure = false;
                    out.calls = Vec::new();
                }
            }
        }
        out.body = None;
        out
    }

    /// The defaults of the function at `k` as another file needs them
    /// (`Sig::unset`): those known to have no effect when the values of
    /// some of its own parameters have none.
    fn unset(&self, k: FnKey) -> Vec<(usize, Vec<usize>)> {
        let cx = Cx {
            table: &self.purity,
            defaults: &self.defaults,
        };
        let own = |dep: Dep| (dep.0 == Some(k)).then(|| BTreeSet::from([dep]));
        let defaults = self.defaults.get(&k).into_iter().flatten();
        defaults
            .filter_map(|(j, a)| {
                let ps = value(a, &cx, &mut { own })?;
                Some((*j, ps.into_iter().map(|(_, i)| i).collect()))
            })
            .collect()
    }
}

/// The bodies whose summaries one effect reads: a known callee's, those
/// of the functions given to it, and those of the callee's defaults.
fn reads(e: &Effect, defaults: &Defaults) -> Vec<FnKey> {
    let Effect::Call(callee, args) = e else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut given: Vec<&ArgVal> = args.iter().map(|(_, a)| a).collect();
    if let Callee::Known(sig) = callee {
        out.extend(sig.body);
        let unset = sig.body.and_then(|k| defaults.get(&k));
        given.extend(unset.into_iter().flatten().map(|(_, a)| a));
    }
    for a in given {
        if let ArgVal::Fn(Callee::Known(sig)) = a {
            out.extend(sig.body);
        }
    }
    out
}

/// A body's summary from what it does.
fn summary_of(effects: &[Effect], cx: &Cx) -> Purity {
    let mut ps = BTreeSet::new();
    for e in effects {
        ps.extend(eval(e, cx)?);
    }
    Some(ps)
}

/// A function's own summary: its body's, or what its signature says.
fn summary(sig: &Sig, table: &HashMap<FnKey, Purity>) -> Purity {
    if let Some(k) = sig.body
        && let Some(p) = table.get(&k)
    {
        return p.clone();
    }
    sig.pure
        .then(|| sig.calls.iter().map(|i| (sig.body, *i)).collect())
}

/// What one effect needs of the parameters of the function it is in.
fn eval(e: &Effect, cx: &Cx) -> Purity {
    let Effect::Call(callee, args) = e else {
        return None;
    };
    match callee {
        Callee::Unknown => None,
        Callee::Param(i) => Some(BTreeSet::from([*i])),
        Callee::Known(sig) => {
            let mut ps = BTreeSet::new();
            for (owner, j) in summary(sig, cx.table)? {
                if owner != sig.body {
                    // a parameter the callee caught from around it
                    ps.insert((owner, j));
                    continue;
                }
                ps.extend(given(sig, args, j, cx, 0)?);
            }
            Some(ps)
        }
    }
}

/// What the value this call gives the callee's parameter `j` needs to
/// have no effect when called: the argument's, or the default's when the
/// call leaves the parameter out (FE91).
fn given(sig: &Sig, args: &[(usize, ArgVal)], j: usize, cx: &Cx, depth: usize) -> Purity {
    if let Some((_, a)) = args.iter().find(|(k, _)| *k == j) {
        // a parameter in an argument is one of the function the call is in
        return value(a, cx, &mut |dep| Some(BTreeSet::from([dep])));
    }
    // A default reads the parameters before it only: the depth is below
    // their number in a program that compiles.
    if depth > sig.params.len() {
        return None;
    }
    let Some(k) = sig.body else {
        // a function of another file: what its signature says of them
        let (_, needs) = sig.unset.iter().find(|(i, _)| *i == j)?;
        let mut ps = BTreeSet::new();
        for i in needs {
            ps.extend(given(sig, args, *i, cx, depth + 1)?);
        }
        return Some(ps);
    };
    let (_, a) = cx.defaults.get(&k)?.iter().find(|(i, _)| *i == j)?;
    // a parameter of the callee in its default is what this call gives it
    value(a, cx, &mut |dep| {
        if dep.0 == sig.body {
            given(sig, args, dep.1, cx, depth + 1)
        } else {
            Some(BTreeSet::from([dep]))
        }
    })
}

/// What the value `a` needs to have no effect when called. `param` says
/// what a parameter in it stands for.
fn value(a: &ArgVal, cx: &Cx, param: &mut dyn FnMut(Dep) -> Purity) -> Purity {
    match a {
        ArgVal::Data => Some(BTreeSet::new()),
        ArgVal::Param(i) | ArgVal::Fn(Callee::Param(i)) => param(*i),
        ArgVal::Fn(Callee::Known(s)) => {
            // called with values it does not know: it must be pure
            // whatever it is given; what it caught from around it is
            // still to be known
            let mut ps = BTreeSet::new();
            for (owner, k) in summary(s, cx.table)? {
                if owner == s.body {
                    return None;
                }
                ps.extend(param((owner, k))?);
            }
            Some(ps)
        }
        ArgVal::Fn(Callee::Unknown) | ArgVal::Unknown => None,
    }
}

/// The parameters a function from the spec marked `pure` calls: those
/// typed `fn` (D175).
pub(super) fn spec_calls(sig: &Sig) -> Vec<usize> {
    sig.fn_params()
}
