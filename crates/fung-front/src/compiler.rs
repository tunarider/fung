//! Turns a resolved core tree into bytecode. It is a single recursive walk: each core form knows
//! how to emit itself, every emitted instruction carries the position of
//! the node it came from, and a `tail` flag follows the walk so calls in
//! tail position become TAILCALL (03. 꼬리 위치).
//!
//! Recursion follows tree depth, so callers with very deep trees need a
//! large stack (see `parser`).

mod fn_;
mod fold;
mod m4;
mod m6;
mod moves;
mod pattern;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};

use crate::bytecode::{Op, Proto};
use crate::consts::Const;
use crate::diag::{Arg, Diag, error};
use crate::resolve::Resolved;
use crate::source::Pos;
use crate::tree::{CaptureKind, Head, Lit, Node};

/// Configures compilation of one file.
#[derive(Clone, Debug, Default)]
pub struct Options<'s> {
    /// The file's text, for assert and dbg source spans (08), borrowed
    /// from the loader (FE39).
    pub source: &'s str,
    /// The file's name as positions print it (`-e`, `t.fung`): the place
    /// `dbg` reports.
    pub file: &'s str,
    /// Register test blocks (`fung test` / `check`); false drops them.
    pub tests: bool,
    /// The program's last expression is its value; otherwise it is
    /// discarded like a statement (01: 버려지는 자리), and the program's
    /// value is nil.
    pub keep_value: bool,
}

struct Compiler<'a> {
    proto: Proto,
    prelude: &'a BTreeSet<String>,
    opts: &'a Options<'a>,
    /// Byte offsets where the source's lines start (`start_pos`).
    lines: &'a [usize],
    /// The operators that fold to a constant, by node number
    /// (`fold::constants`).
    folds: &'a HashMap<u32, Const>,
    /// Where this frame's locals hand over (MOVELOCAL) and let go of
    /// (CLEARLOCAL) their values (`moves::lives`, 03: 값의 수명): the
    /// compiler only looks them up.
    lives: moves::Lives,
    /// The UNWRAPTESTs of `?` and their places, whose returns go after
    /// the function's end (`emit_stubs`).
    stubs: Vec<(usize, Pos)>,
    /// Where a value in tail position is returned: the function body's
    /// place, or a `return`'s. A branch that returns by itself (VM10 f)
    /// checks the return type there, as the function's end would.
    ret_pos: Pos,
    /// The names this frame's slots are given (`FnInfo::locals`), and
    /// per slot which of them it has in the code written so far, from 1
    /// (`name_slot`): what `fung dump` shows after a slot number.
    decls: &'a [(usize, String)],
    named: Vec<u32>,
    /// Nothing receives what this function returns (a `for`'s body, a
    /// `test` block): its body is statements, each end discarded where
    /// it stands, and it returns nil (VM71).
    discards: bool,
}

/// Produces the `<main>` proto for a resolved program. Prelude names
/// become `Const::Builtin(name)` (`args` is `Const::Args`). The main
/// body never uses tail calls: it is the entry frame.
pub fn compile(
    res: &Resolved,
    prelude: &BTreeSet<String>,
    opts: &Options<'_>,
) -> Result<Proto, Diag> {
    let lines = line_starts(opts.source);
    let folds = fold::constants(&res.core);
    let mut c = Compiler {
        proto: Proto {
            name: "<main>".into(),
            num_locals: res.num_locals,
            held: res.held.clone(),
            global_names: res.globals.clone(),
            exports: res.exports.clone(),
            ..Proto::default()
        },
        prelude,
        opts,
        lines: &lines,
        folds: &folds,
        lives: moves::lives(&res.core, false),
        stubs: Vec::new(),
        ret_pos: res.core.pos,
        decls: &res.locals,
        named: Vec::new(),
        discards: false,
    };
    if opts.keep_value {
        c.block(&res.core, false)?;
    } else {
        // The program's last expression is a statement like the others,
        // and the program's value is nil.
        c.stmts(&res.core)?;
        let pos = match res.core.kids.last() {
            Some(last) if is_statement(last) => last.pos,
            Some(last) => c.start_pos(last),
            None => res.core.pos,
        };
        c.emit_const(Const::Nil, pos);
    }
    c.proto.emit(Op::Return, 0, res.core.pos);
    c.emit_stubs();
    c.proto.thread_jumps();
    c.proto.check_operands()?;
    // Every program is checked before it runs, in a release build too
    // (VM22, VM41): what the VM takes on trust is an internal error here,
    // before anything has run, instead of a panic or a wrong value there.
    // One pass over the code; it does not show in a program's start.
    if let Err(v) = crate::bytecode::verify(&c.proto) {
        return Err(internal(res.core.pos, format!("compiler: {v}")));
    }
    Ok(c.proto)
}

/// The byte offsets where `src`'s lines start.
fn line_starts(src: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(src.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

/// Adds the local slots `n` reads in this function's frame to `out`: its
/// `(local i)` leaves, and the locals a function made there captures (a
/// capture copies, so it is a read). A nested function's own code runs in
/// its own frame; a pattern or an assignment's target only writes.
fn local_reads(n: &Node, out: &mut BTreeSet<usize>) {
    match n.head {
        Head::Local => {
            out.insert(lit_index(n));
        }
        Head::Fn => {
            if let Lit::Fn(info) = &n.lit {
                for c in &info.captures {
                    if c.kind == CaptureKind::Local {
                        out.insert(c.index);
                    }
                }
            }
        }
        Head::Let => local_reads(&n.kids[1], out),
        Head::Arm => {
            for k in &n.kids[1..] {
                local_reads(k, out);
            }
        }
        _ => {
            for k in &n.kids {
                local_reads(k, out);
            }
        }
    }
}

/// The items `Compiler::block` compiles as statements (no value).
fn is_statement(n: &Node) -> bool {
    matches!(n.head, Head::Let | Head::Import | Head::Assert | Head::Test)
}

/// An `if` without `else`: desugared with a `nil` else branch.
fn is_if_without_else(n: &Node) -> bool {
    n.head == Head::If && n.kids[2].head == Head::Nil
}

/// `a and b` or `a or b` as desugar writes them: `(if a (bool b) false)`
/// and `(if a true (bool b))`, with `b` the right side, still checked.
enum Logic<'a> {
    And(&'a Node, &'a Node),
    Or(&'a Node, &'a Node),
}

fn logic(n: &Node) -> Option<Logic<'_>> {
    if n.head != Head::If {
        return None;
    }
    let is_bool =
        |k: &Node, b: bool| k.head == Head::Bool && matches!(k.lit, Lit::Bool(x) if x == b);
    let checked = |k: &Node| k.head == Head::Op && lit_str(k) == crate::tree::BOOL_CHECK;
    let [a, then, other] = &n.kids[..] else {
        return None;
    };
    if checked(then) && is_bool(other, false) {
        return Some(Logic::And(a, then));
    }
    if is_bool(then, true) && checked(other) {
        return Some(Logic::Or(a, other));
    }
    None
}

/// Whether `n` always makes a bool, or fails: a comparison, `in`, `not`,
/// `and`, `or` or a bool literal. CHECKBOOL after one is left out (VM10 d).
fn makes_bool(n: &Node) -> bool {
    match n.head {
        Head::Bool => true,
        Head::Op => matches!(
            lit_str(n),
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "in" | "not" | crate::tree::BOOL_CHECK
        ),
        Head::If => logic(n).is_some(),
        _ => false,
    }
}

/// `not e` where `e` always makes a bool: a condition can test `e` with
/// the targets swapped, with no NOT and no other error (VM27).
fn is_not_of_bool(n: &Node) -> bool {
    n.head == Head::Op && lit_str(n) == "not" && n.kids.len() == 1 && makes_bool(&n.kids[0])
}

/// An E0801 internal error.
fn internal(pos: Pos, msg: String) -> Diag {
    error("E0801", pos, vec![Arg::Str(msg)])
}

/// The constant of a string literal: text, or bytes (L4).
fn str_const(n: &Node) -> Const {
    match &n.lit {
        Lit::Bytes(b) => Const::Bytes(b.clone()),
        _ => Const::Str(lit_str(n).to_string()),
    }
}

fn lit_str(n: &Node) -> &str {
    match &n.lit {
        Lit::Str(s) => s,
        _ => "",
    }
}

fn lit_index(n: &Node) -> usize {
    match n.lit {
        Lit::Int(i) => i as usize,
        _ => 0,
    }
}

/// The constant a prelude name compiles to, as `fung dump` shows it:
/// functions print as `<fn name>`, and `args` is the program's
/// argument list, which is empty when compiling (`fung dump` passes none).
fn prelude_const(name: &str) -> Const {
    if name == "args" {
        return Const::Args;
    }
    Const::Builtin(name.to_string())
}

fn binary_op(op: &str) -> Option<Op> {
    Some(match op {
        "+" => Op::Add,
        "-" => Op::Sub,
        "*" => Op::Mul,
        "/" => Op::Div,
        "//" => Op::FloorDiv,
        "%" => Op::Mod,
        "**" => Op::Pow,
        "==" => Op::Eq,
        "!=" => Op::Ne,
        "<" => Op::Lt,
        ">" => Op::Gt,
        "<=" => Op::Le,
        ">=" => Op::Ge,
        "in" => Op::In,
        _ => return None,
    })
}

fn unary_op(op: &str) -> Option<Op> {
    Some(match op {
        "-" => Op::Neg,
        "not" => Op::Not,
        crate::tree::BOOL_CHECK => Op::CheckBool,
        _ => return None,
    })
}

impl Compiler<'_> {
    /// Where `n`'s source text starts: a call's own position is its `(`,
    /// an operator's is the operator. Falls back to `n.pos` without a span.
    fn start_pos(&self, n: &Node) -> Pos {
        let src = self.opts.source;
        if n.end == 0 || n.off > src.len() || !src.is_char_boundary(n.off) {
            return n.pos;
        }
        let line = self.lines.partition_point(|&s| s <= n.off);
        let from = self.lines[line - 1];
        Pos {
            file: n.pos.file,
            line: line as u32,
            col: src[from..n.off].chars().count() as u32 + 1,
        }
    }

    fn emit_const(&mut self, c: Const, pos: Pos) {
        let i = self.proto.add_const(c);
        self.proto.emit(Op::Const, i, pos);
    }

    /// Compiles `(do e…)` leaving the block's value on the stack: the last
    /// expression's value, or nil when the block ends in a statement (01:
    /// 블록이 문장으로 끝나면 nil). Only the last expression is in tail
    /// position.
    fn block(&mut self, n: &Node, tail: bool) -> Result<(), Diag> {
        self.block_as(n, Some(tail))
    }

    /// Compiles `(do e…)` as statements, the last one too: nothing is
    /// left on the stack (the body of an `if` statement, of a function
    /// whose value is no one's).
    fn stmts(&mut self, n: &Node) -> Result<(), Diag> {
        self.block_as(n, None)
    }

    /// `block` when `value` says whether the block's value is in tail
    /// position, `stmts` when it is `None`.
    fn block_as(&mut self, n: &Node, value: Option<bool>) -> Result<(), Diag> {
        if n.kids.is_empty() {
            if value.is_some() {
                self.emit_const(Const::Nil, n.pos);
            }
            return Ok(());
        }
        let last_i = n.kids.len() - 1;
        for (i, k) in n.kids.iter().enumerate() {
            let last = i == last_i;
            let stmt = match k.head {
                Head::Let => Some(self.let_stmt(k)),
                Head::Import => Some(self.import_stmt(k)),
                Head::Assert => Some(self.assert_stmt(k)),
                Head::Test => Some(self.test_stmt(k)),
                _ => None,
            };
            if let Some(r) = stmt {
                r?;
                if !last {
                    self.let_go(k);
                } else if value.is_some() {
                    self.emit_const(Const::Nil, k.pos);
                }
                continue;
            }
            if !last && is_if_without_else(k) {
                self.if_stmt(k)?;
                self.let_go(k);
                continue;
            }
            match value {
                Some(tail) if last => self.expr(k, tail)?,
                _ => {
                    self.discard(k)?;
                    if !last {
                        self.let_go(k);
                    }
                }
            }
        }
        Ok(())
    }

    /// Compiles expression `k` where its value is discarded (01: 버려지는
    /// 자리), leaving nothing on the stack. The value of a block, an `if`
    /// or a `match` is the value its taken branch ends in, so each end is
    /// discarded where it stands: a discarded Err (E0606) is reported at
    /// the expression that made it, in the middle of a block or at its
    /// end (VM71). Any other expression is discarded where it starts.
    fn discard(&mut self, k: &Node) -> Result<(), Diag> {
        match k.head {
            Head::Do => self.stmts(k),
            Head::If | Head::Then => self.choice(k, None),
            Head::Match => self.match_as(k, None),
            // the `else` an `if` statement does not have
            Head::Nil => Ok(()),
            _ => {
                self.expr(k, false)?;
                // What ended the frame (`return e`) left no value (VM46).
                if !self.proto.ends_closed() {
                    let pos = self.start_pos(k);
                    self.proto.emit(Op::Pop, 0, pos);
                }
                Ok(())
            }
        }
    }

    /// Compiles branch `n` of a choice: its value in tail position or
    /// not (`Some`), or discarded (`None`).
    pub(super) fn branch(&mut self, n: &Node, value: Option<bool>) -> Result<(), Diag> {
        match value {
            Some(tail) => self.expr(n, tail),
            None => self.discard(n),
        }
    }

    /// Ends statement `k` of a block: lets go of the locals nothing reads
    /// after it (03: 값의 수명).
    /// Where the statement starts is found only when there is something
    /// to let go of: finding it reads the line from its start (VM51).
    fn let_go(&mut self, k: &Node) {
        if let Some(slots) = self.lives.after.get(&k.id).cloned() {
            let pos = self.start_pos(k);
            self.clear(Some(slots), pos);
        }
    }

    /// Starts branch `n` (`moves::Lives::entry`): lets go of what is dead
    /// on it (VM19). Its start is found only when there is something to
    /// let go of (VM51).
    pub(super) fn enter(&mut self, n: &Node) {
        if self.lives.entry.contains_key(&n.id) {
            let pos = self.start_pos(n);
            self.enter_at(n.id, pos);
        }
    }

    /// Starts the branch the analysis knows by node number `id`.
    pub(super) fn enter_at(&mut self, id: u32, pos: Pos) {
        self.clear(self.lives.entry.get(&id).cloned(), pos);
    }

    /// Emits CLEARLOCAL for each slot.
    fn clear(&mut self, slots: Option<Vec<usize>>, pos: Pos) {
        for slot in slots.into_iter().flatten() {
            self.proto.emit(Op::ClearLocal, slot, pos);
        }
    }

    /// Compiles an assignment: the value, then a store into the slot or
    /// global that resolve chose — or a MATCHORFAIL for a destructuring
    /// pattern.
    fn let_stmt(&mut self, n: &Node) -> Result<(), Diag> {
        self.expr(&n.kids[1], false)?;
        let target = &n.kids[0];
        match target.head {
            Head::Ptuple
            | Head::Plist
            | Head::Pmap
            | Head::Ptag
            | Head::Palt
            | Head::Plit
            | Head::Pnil
            | Head::Psym
            | Head::Pwild
            | Head::Pbind => {
                let idx = self.add_pattern(target)?;
                self.proto.emit(Op::MatchOrFail, idx, target.pos);
                Ok(())
            }
            _ => self.store_ref(target),
        }
    }

    /// Notes the name the `(local n)` node `n` was written with, when
    /// the slot did not have it yet: from the next instruction on the
    /// slot is called that (`Proto::locals`). A slot's name changes only
    /// where a later block binds the slot again, and the code of a block
    /// is written in one piece, so the latest name is the one in force.
    pub(super) fn name_slot(&mut self, n: &Node) {
        let Some((_, name)) = (n.decl as usize)
            .checked_sub(1)
            .and_then(|d| self.decls.get(d))
        else {
            return;
        };
        let slot = lit_index(n);
        if self.named.len() <= slot {
            self.named.resize(slot + 1, 0);
        }
        if self.named[slot] == n.decl {
            return;
        }
        let had = self.named[slot] as usize;
        self.named[slot] = n.decl;
        // what desugar names itself it may bind twice under one name
        if had > 0 && self.decls[had - 1].1 == *name {
            return;
        }
        self.proto.locals.push(crate::bytecode::Local {
            slot,
            name: name.clone(),
            from: self.proto.code.len(),
        });
    }

    /// Emits the store into a resolved `(local n)` or `(global n)`.
    fn store_ref(&mut self, target: &Node) -> Result<(), Diag> {
        let op = match target.head {
            Head::Local => {
                self.name_slot(target);
                Op::StoreLocal
            }
            Head::Global => Op::StoreGlobal,
            h => {
                return Err(internal(
                    target.pos,
                    format!("compiler: unresolved assignment target {}", h.as_str()),
                ));
            }
        };
        self.proto.emit(op, lit_index(target), target.pos);
        Ok(())
    }

    /// Compiles `(import key binding (member name binding)…)`: the module
    /// value comes from IMPORT (cached after the first run, 04) and is
    /// stored into the module name and each listed member.
    fn import_stmt(&mut self, n: &Node) -> Result<(), Diag> {
        let key = self.proto.add_const(Const::Str(lit_str(n).to_string()));
        if n.kids[0].head != Head::Nil {
            self.proto.emit(Op::Import, key, n.pos);
            self.store_ref(&n.kids[0])?;
        }
        for m in &n.kids[1..] {
            self.proto.emit(Op::Import, key, m.pos);
            let name = self.proto.add_const(Const::Str(lit_str(m).to_string()));
            self.proto.emit(Op::Field, name, m.pos);
            self.store_ref(&m.kids[0])?;
        }
        Ok(())
    }

    /// Compiles an expression; `tail` says whether its value is what the
    /// enclosing function returns.
    fn expr(&mut self, n: &Node, tail: bool) -> Result<(), Diag> {
        let pos = n.pos;
        match n.head {
            Head::Do => return self.block(n, tail),
            Head::Int | Head::Float | Head::Bool | Head::Nil => {
                let c = match n.lit {
                    Lit::Int(i) => Const::Int(i),
                    Lit::Float(f) => Const::Float(f),
                    Lit::Bool(b) => Const::Bool(b),
                    _ => Const::Nil,
                };
                self.emit_const(c, pos);
            }
            Head::String => self.emit_const(str_const(n), pos),
            Head::Symbol => self.emit_const(Const::Sym(lit_str(n).to_string()), pos),
            Head::Duration => {
                let ns = if let Lit::Dur(d) = n.lit { d } else { 0 };
                self.emit_const(Const::Dur(ns), pos);
            }
            Head::Local => {
                self.name_slot(n);
                let slot = lit_index(n);
                // The last read moves the value out of the slot.
                let op = if self.lives.moves.contains(&n.id) {
                    Op::MoveLocal
                } else {
                    Op::LoadLocal
                };
                self.proto.emit(op, slot, pos);
            }
            Head::Global => _ = self.proto.emit(Op::LoadGlobal, lit_index(n), pos),
            Head::Captured => _ = self.proto.emit(Op::LoadCaptured, lit_index(n), pos),
            Head::SelfFn => _ = self.proto.emit(Op::LoadSelf, 0, pos),
            Head::Prelude => {
                let name = lit_str(n);
                if !self.prelude.contains(name) {
                    return Err(internal(
                        pos,
                        format!("compiler: unknown prelude name {name}"),
                    ));
                }
                self.emit_const(prelude_const(name), pos);
            }
            Head::Op => {
                if let Some(c) = self.folds.get(&n.id) {
                    self.emit_const(c.clone(), pos);
                } else {
                    return self.op(n, tail);
                }
            }
            Head::If | Head::Then => return self.choice(n, Some(tail)),
            // An interpolation of literals is folded (VM31).
            Head::Concat => {
                if let Some(c) = self.folds.get(&n.id) {
                    self.emit_const(c.clone(), pos);
                } else {
                    self.kids(n)?;
                    self.proto.emit(Op::Concat, n.kids.len(), pos);
                }
            }
            Head::List
            | Head::Map
            | Head::Tuple
            | Head::Tag
            | Head::Range
            | Head::Index
            | Head::Slice
            | Head::Field => return self.collection(n),
            Head::Unwrap => return self.unwrap(n),
            Head::Coalesce => return self.coalesce(n, tail),
            Head::Match => return self.match_as(n, Some(tail)),
            Head::Call => return self.call(n, tail),
            Head::Fn => {
                let idx = self.function(n)?;
                self.proto.emit(Op::Closure, idx, pos);
                self.captured(n);
            }
            Head::Return => return self.return_expr(n),
            // Assignment is a statement (01); it cannot appear in
            // expression position.
            Head::Let => return Err(internal(pos, "compiler: let outside a block".into())),
            h => {
                return Err(internal(
                    pos,
                    format!("compiler: unknown core form {}", h.as_str()),
                ));
            }
        }
        Ok(())
    }

    /// `(op name a [b])`: the operands, then the operator. A missing table
    /// entry must be an error, not a wrong opcode: later milestones add
    /// operators to the parser first.
    fn op(&mut self, n: &Node, tail: bool) -> Result<(), Diag> {
        let name = lit_str(n);
        // A value that is a bool already needs no check (VM10 d); its
        // value is this one's, so it keeps the tail position (VM28).
        if name == crate::tree::BOOL_CHECK && makes_bool(&n.kids[0]) {
            return self.expr(&n.kids[0], tail);
        }
        // The right side of `and`/`or` in tail position is a tail call
        // (D97): the frame takes the bool check along to where the value
        // is returned, as it takes a return type's (D44).
        if name == crate::tree::BOOL_CHECK
            && tail
            && n.kids[0].head == Head::Call
            && !self.is_dbg_call(&n.kids[0])
        {
            return self.call_checked(&n.kids[0], true, Some(n.pos));
        }
        self.kids(n)?;
        let op = if n.kids.len() == 2 {
            binary_op(name)
        } else {
            unary_op(name)
        };
        let Some(op) = op else {
            return Err(internal(
                n.pos,
                format!("compiler: unknown operator {name}"),
            ));
        };
        self.proto.emit(op, 0, n.pos);
        Ok(())
    }

    /// After CLOSURE for `fn` node `n`: lets go of the locals whose last
    /// read was its capture (VM19).
    pub(super) fn captured(&mut self, n: &Node) {
        self.clear(self.lives.closure.get(&n.id).cloned(), n.pos);
    }

    /// An `if` or a `then … else` whose value is in tail position or not
    /// (`Some`), or discarded (`None`). Each branch lets go, as it
    /// starts, of what only the other reads (VM19).
    fn choice(&mut self, n: &Node, value: Option<bool>) -> Result<(), Diag> {
        let mut to_else = Vec::new();
        self.cond(&n.kids[0], &mut to_else)?;
        self.enter(&n.kids[1]);
        self.branch(&n.kids[1], value)?;
        // A discarded `if` without `else` has no code to jump past,
        // unless the missing side lets go of something.
        let bare = value.is_none()
            && n.kids[2].head == Head::Nil
            && !self.lives.entry.contains_key(&n.kids[2].id);
        let to_end = match bare {
            true => None,
            false => self.end_branch(value == Some(true), n.pos),
        };
        self.patch_all(&to_else);
        self.enter(&n.kids[2]);
        self.branch(&n.kids[2], value)?;
        if let Some(j) = to_end {
            self.proto.patch(j, self.proto.code.len());
        }
        Ok(())
    }

    /// A statement `if` without `else` (VM10 e): its value is discarded,
    /// so the branch taken discards its own value, each end where it
    /// stands (`discard`), and the other makes none.
    fn if_stmt(&mut self, k: &Node) -> Result<(), Diag> {
        let mut to_end = Vec::new();
        self.cond(&k.kids[0], &mut to_end)?;
        self.enter(&k.kids[1]);
        self.discard(&k.kids[1])?;
        self.patch_all(&to_end);
        Ok(())
    }

    /// Compiles condition `n` as jumps (VM10 d): it falls through when
    /// true, and each jump it pushes on `fails` goes where false goes. An
    /// `and` or `or` jumps straight to its target instead of making a
    /// bool to test again; JUMPIFFALSE checks the type as CHECKBOOL would,
    /// at the same place.
    fn cond(&mut self, n: &Node, fails: &mut Vec<usize>) -> Result<(), Diag> {
        match logic(n) {
            // The right side is a branch: it lets go, as it starts, of
            // what only the other path reads (VM19).
            Some(Logic::And(a, b)) => {
                self.cond(a, fails)?;
                self.enter(b);
                self.cond(b, fails)?;
            }
            Some(Logic::Or(a, b)) => {
                let mut to_true = Vec::new();
                self.cond_true(a, &mut to_true)?;
                self.enter(b);
                self.cond(b, fails)?;
                self.patch_all(&to_true);
            }
            None if n.head == Head::Op && lit_str(n) == crate::tree::BOOL_CHECK => {
                self.cond(&n.kids[0], fails)?
            }
            // `not e` of a bool `e` is `e` with the targets swapped (VM27).
            None if is_not_of_bool(n) => self.cond_true(&n.kids[0], fails)?,
            // A literal condition is known (VM31): true falls through,
            // false always goes where false goes.
            None if n.head == Head::Bool => {
                if matches!(n.lit, Lit::Bool(false)) {
                    fails.push(self.proto.emit(Op::Jump, 0, n.pos));
                }
            }
            None => {
                self.expr(n, false)?;
                // The jump carries the condition's position so a non-bool
                // condition is reported where the condition is.
                fails.push(self.proto.emit(Op::JumpIfFalse, 0, n.pos));
            }
        }
        Ok(())
    }

    /// `cond` the other way round (VM27): it falls through when `n` is
    /// false, and each jump it pushes on `trues` goes where true goes.
    fn cond_true(&mut self, n: &Node, trues: &mut Vec<usize>) -> Result<(), Diag> {
        match logic(n) {
            Some(Logic::And(a, b)) => {
                let mut to_false = Vec::new();
                self.cond(a, &mut to_false)?;
                self.enter(b);
                self.cond_true(b, trues)?;
                self.patch_all(&to_false);
            }
            Some(Logic::Or(a, b)) => {
                self.cond_true(a, trues)?;
                self.enter(b);
                self.cond_true(b, trues)?;
            }
            None if n.head == Head::Op && lit_str(n) == crate::tree::BOOL_CHECK => {
                self.cond_true(&n.kids[0], trues)?
            }
            None if is_not_of_bool(n) => self.cond(&n.kids[0], trues)?,
            None if n.head == Head::Bool => {
                if matches!(n.lit, Lit::Bool(true)) {
                    trues.push(self.proto.emit(Op::Jump, 0, n.pos));
                }
            }
            None => {
                self.expr(n, false)?;
                trues.push(self.proto.emit(Op::JumpIfTrue, 0, n.pos));
            }
        }
        Ok(())
    }

    /// Points every jump in `jumps` here.
    pub(super) fn patch_all(&mut self, jumps: &[usize]) {
        let here = self.proto.code.len();
        for &j in jumps {
            self.proto.patch(j, here);
        }
    }

    /// Ends a branch whose value is the expression's. In tail position the
    /// value is what the function returns, so the branch returns there
    /// (VM10 f); otherwise it jumps past the other branches: that jump is
    /// returned for patching.
    pub(super) fn end_branch(&mut self, tail: bool, pos: Pos) -> Option<usize> {
        if tail {
            self.end_tail(self.ret_pos);
            return None;
        }
        // A branch that ended the frame itself (`return`) needs no jump
        // past the others (VM28).
        if self.proto.ends_closed() {
            return None;
        }
        Some(self.proto.emit(Op::Jump, 0, pos))
    }

    /// Ends code in tail position: returns its value, unless it ended in a
    /// TAILCALL or RETURN already (VM17). Such a call ends the frame by
    /// itself, and nothing in a tail position jumps to its end (every
    /// branch of a choice there returns by itself), so nothing after it
    /// could run.
    pub(super) fn end_tail(&mut self, pos: Pos) {
        let done = self
            .proto
            .code
            .last()
            .is_some_and(|i| matches!(i.op(), Op::TailCall | Op::TailCallSpread | Op::Return));
        if !done {
            self.emit_return(pos);
        }
    }

    /// Returns the value on the stack, checked against the return type.
    pub(super) fn emit_return(&mut self, pos: Pos) {
        if self.proto.return_type >= 0 {
            let rt = self.proto.return_type as usize;
            self.proto.emit(Op::CheckReturn, rt, pos);
        }
        self.proto.emit(Op::Return, 0, pos);
    }

    /// The returns of `?` (VM10 f): UNWRAPTEST jumps to these after the
    /// function's own end, so its success path goes straight on. Each has
    /// its `?`'s place.
    ///
    /// Where nothing receives what the function returns (a `test`
    /// block), the Err is discarded at its `?` (VM71).
    fn emit_stubs(&mut self) {
        for (at, pos) in std::mem::take(&mut self.stubs) {
            self.proto.patch(at, self.proto.code.len());
            if self.discards {
                self.proto.emit(Op::Pop, 0, pos);
                self.emit_const(Const::Nil, pos);
            }
            self.emit_return(pos);
        }
    }

    /// `return e`. Where nothing receives what the function returns (a
    /// `test` block), `e` is discarded at the `return` (VM71).
    fn return_expr(&mut self, n: &Node) -> Result<(), Diag> {
        if self.discards {
            self.expr(&n.kids[0], false)?;
            if !self.proto.ends_closed() {
                self.proto.emit(Op::Pop, 0, n.pos);
                self.emit_const(Const::Nil, n.pos);
                self.emit_return(n.pos);
            }
            return Ok(());
        }
        let outer = std::mem::replace(&mut self.ret_pos, n.pos);
        self.expr(&n.kids[0], true)?;
        self.ret_pos = outer;
        self.end_tail(n.pos);
        Ok(())
    }
}
