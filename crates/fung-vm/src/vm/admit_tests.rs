//! A built-in takes every type its table admits (D196).
//!
//! A built-in's parameter types are written twice: in its table
//! (`param("x").of("int | float")`), which the call checks before the
//! body runs and the compiler checks a literal against, and in its body,
//! which is Rust and may refuse a value again. The other test of the
//! table (`a_builtins_parameter_types_are_checked_as_a_fung_functions_are`)
//! goes from the table to the check. This one goes the other way: a body
//! that refuses a whole type the table admits has a rule the table does
//! not show (a parameter with no type admits every type), so the literal
//! is not checked when compiled and the error is not E0403. `int(x)` was
//! such a parameter, found by reading four reviews running.
//!
//! Every parameter of the prelude and of the standard modules is given
//! values of every type its table admits, in a program of its own; the
//! type is admitted when one call returns. A type no call returns for is
//! listed in `REFUSED` with the rule that refuses it, or the test fails;
//! a line of `REFUSED` that is refused no longer fails it too.

use std::collections::BTreeSet;

use fung_front::resolve::{Sig, SigParam};

use crate::testutil::{run, temp_dir};

/// Every type a value has, by the name a type annotation gives it; the
/// tags stand for all tag types.
const TYPES: &[&str] = &[
    "int", "float", "str", "bool", "nil", "sym", "dur", "list", "map", "tuple", "range", "fn",
    "Ok", "Err", "tag", "atom", "sender", "receiver", "task", "scope", "file", "time", "module",
];

/// Values of a type, as the program writes them. The names are set up
/// by `program`. `TMP` is the test's own directory.
fn samples(ty: &str) -> &'static [&'static str] {
    match ty {
        "int" => &["1", "0", "3"],
        "float" => &["1.5"],
        "str" => &["\"ab\"", "\"\"", "\"YYYY-MM-DD\""],
        "bool" => &["true", "false"],
        "nil" => &["nil"],
        "sym" => &["'a", "'read", "'write", "Red"],
        "dur" => &["1ms", "0s"],
        "list" => &["[1, 2]", "[]", "[\"a\", \"b\"]", "[[1], [2]]", "[_crx]"],
        "map" => &["{a: 1}", "{}", "{a: \"b\"}"],
        "tuple" => &["(1, 2)"],
        "range" => &["(1..3)", "(0..0)"],
        // the one most functions take first
        "fn" => &["_p1", "_f0", "_r1", "_f2", "_r0", "_f1", "_k1"],
        "Ok" => &["Ok(1)"],
        "Err" => &["Err(\"e\")"],
        "tag" => &["Circle(1)"],
        "atom" => &["_a"],
        "sender" => &["_tx", "_ctx"],
        "receiver" => &["_rx", "_crx"],
        "task" => &["_t"],
        "scope" => &["_sc", "_sc2"],
        "file" => &["_fr", "_fw"],
        "time" => &["time.now()"],
        "module" => &["time"],
        _ => panic!("no sample of type `{ty}`: add one to `samples`"),
    }
}

/// The types a parameter's table admits: all of them when it has none.
fn admitted(p: &SigParam) -> Vec<String> {
    let Some(types) = &p.types else {
        return TYPES.iter().map(|t| t.to_string()).collect();
    };
    let mut out = Vec::new();
    for t in types {
        match t.as_str() {
            "num" => out.extend(["int".to_string(), "float".to_string()]),
            _ => out.push(t.clone()),
        }
    }
    out
}

/// The values a call gives the parameter `p` of `callee` for the type
/// `ty`: the type's samples, but for the texts that name something
/// outside the program (a file, a command, a URL), which stay inside the
/// test's directory and on this machine.
fn values(callee: &str, p: &SigParam, ty: &str) -> Vec<&'static str> {
    if ty != "str" && ty != "list" {
        return samples(ty).to_vec();
    }
    let module = callee.split_once('.').map(|(m, _)| m);
    match (module, callee, p.name.as_str(), ty) {
        (Some("fs"), _, "path" | "from", "str") => {
            vec!["\"TMP/in.txt\"", "\"TMP/sub\"", "\"TMP/none\""]
        }
        (Some("fs"), _, "to", "str") => vec!["\"TMP/out.txt\""],
        (Some("fs"), _, "dir", "str") => vec!["\"TMP/sub\"", "\"TMP\""],
        (Some("fs"), _, "pattern", "str") => vec!["\"TMP/*.txt\""],
        (Some("fs"), _, "text" | "line", "str") => samples(ty).to_vec(),
        (Some("fs"), _, name, "str") => {
            panic!("`{callee}`: say in `values` what text `{name}` is given")
        }
        (_, "exec", "cmd", "list") => vec!["[\"true\"]"],
        (_, "sh", "cmd", "str") => vec!["\"true\""],
        (_, "exec" | "sh", "cwd", "str") => vec!["\"TMP\""],
        (Some("http"), "http.get" | "http.post" | "http.request", "url", "str") => {
            vec!["\"http://127.0.0.1:9/\""]
        }
        (Some("http"), _, "method", "str") => vec!["\"GET\""],
        _ => samples(ty).to_vec(),
    }
}

/// What the other parameters are given while one is tried: values of
/// each type they admit, of a few types when they admit all.
fn others(callee: &str, p: &SigParam) -> Vec<&'static str> {
    let types = match &p.types {
        Some(_) => admitted(p),
        None => ["str", "int", "list", "map", "fn", "nil"]
            .map(String::from)
            .to_vec(),
    };
    types.iter().flat_map(|t| values(callee, p, t)).collect()
}

/// The program that calls `call` once: the names the samples use, then
/// the call, then a line printed when the call returned.
fn program(call: &str, tmp: &str) -> String {
    let mut body = String::from(
        "fn id(v) = v\n\
         fn _f0() = 1\n\
         fn _f1(_x) = 1\n\
         fn _f2(_x, _y) = 1\n\
         fn _p1(_x) = true\n\
         fn _r0() = Ok(1)\n\
         fn _r1(_x) = Ok(1)\n\
         fn _k1(_x) = \"k\"\n\
         _ = scope(fn(_sc):\n  \
         (_tx, _rx) = channel(8)\n  \
         _ = send(_tx, 1)\n  \
         (_ctx, _crx) = channel(1)\n  \
         _ = close(_ctx)\n  \
         _t = spawn(_sc, _f0)\n  \
         _a = atom(1)\n",
    );
    // a scope another task runs in: cancelling it leaves this task be
    if call.contains("_sc2") {
        body.push_str(
            "  (_stx, _srx) = channel(1)\n  \
             (_, _nrx) = channel(1)\n  \
             _ = spawn(_sc, () => scope(fn(s):\n    \
             _ = send(_stx, s)\n    \
             _ = recv(_nrx)\n    \
             nil\n  \
             ;;))\n  \
             _sc2 = recv(_srx)!\n",
        );
    }
    if call.contains("_fr") {
        body.push_str("  _fr = fs.open(\"TMP/in.txt\")!\n");
    }
    if call.contains("_fw") {
        body.push_str("  _fw = fs.open(\"TMP/log.txt\", 'append)!\n");
    }
    body.push_str(&format!("  _ = {call}\n  print(\"accepted\")\n;;)\n"));
    let mut src = String::new();
    for module in ["fs", "path", "json", "time", "regex", "conc", "http"] {
        if body.contains(&format!("{module}.")) || body.contains(&format!("id({module})")) {
            src.push_str(&format!("import {module}\n"));
        }
    }
    src.push_str(&body);
    src.replace("TMP", tmp)
}

/// The test's directory as every program finds it.
fn reset(tmp: &std::path::Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp.join("sub")).expect("make the directory");
    std::fs::write(tmp.join("in.txt"), "one\ntwo\n").expect("write a file");
    std::fs::write(tmp.join("sub/x.txt"), "x\n").expect("write a file");
}

/// The programs tried for one type of one parameter before it counts as
/// refused, and for one `REFUSED` lists already (a type that is admitted
/// is admitted by one of the first calls).
const TRIES: usize = 60;
const TRIES_LISTED: usize = 12;

/// Whether some call of `callee` with a value of type `ty` for its
/// parameter `i` returns, in `tries` calls. The parameters with a
/// default are left out first, then given one at a time: a value may be
/// taken only with another (`perm` with a mode that writes).
fn admits(
    callee: &str,
    sig: &Sig,
    i: usize,
    ty: &str,
    tmp: &std::path::Path,
    tries: usize,
) -> bool {
    let p = &sig.params[i];
    let other = |q: &(usize, &SigParam)| q.0 != i && !q.1.rest;
    // the parameters a call must fill, but the one tried
    let needed: Vec<(usize, Vec<&str>)> = sig
        .params
        .iter()
        .enumerate()
        .filter(|q| other(q) && !q.1.default)
        .map(|(j, q)| (j, others(callee, q)))
        .collect();
    let named: Vec<(usize, &str)> = sig
        .params
        .iter()
        .enumerate()
        .filter(|q| other(q) && q.1.default)
        .flat_map(|(j, q)| others(callee, q).into_iter().map(move |v| (j, v)))
        .collect();
    let combos: usize = needed.iter().map(|(_, c)| c.len()).product();
    let mine = values(callee, p, ty);
    let dir = tmp.to_string_lossy();
    let returns = |combo: usize, value: &str, extra: Option<(usize, &str)>| -> bool {
        // the combination `combo` of the others' values, in order
        let mut n = combo;
        let mut args: Vec<(usize, String)> = Vec::new();
        for (j, choices) in &needed {
            args.push((*j, format!("id({})", choices[n % choices.len()])));
            n /= choices.len();
        }
        let by_name = |j: usize, v: &str| format!("{}: id({v})", sig.params[j].name);
        args.push(match p.default {
            true => (i, by_name(i, value)),
            false => (i, format!("id({value})")),
        });
        if let Some((j, v)) = extra {
            args.push((j, by_name(j, v)));
        }
        // a parameter with a default goes last, by name
        args.sort_by_key(|(j, _)| (sig.params[*j].default, *j));
        let args: Vec<String> = args.into_iter().map(|(_, a)| a).collect();
        let src = program(&format!("{callee}({})", args.join(", ")), &dir);
        if src.contains(&*dir) {
            reset(tmp);
        }
        run(&src).0.contains("accepted")
    };
    let plain = (0..combos).flat_map(|c| mine.iter().map(move |v| (c, *v, None)));
    let with_one = named
        .iter()
        .flat_map(|e| mine.iter().map(move |v| (0, *v, Some(*e))));
    plain
        .take(tries)
        .chain(with_one.take(tries))
        .any(|(combo, value, extra)| returns(combo, value, extra))
}

/// The functions never called here, and why.
const SKIPPED: &[(&str, &str)] = &[
    ("exit", "ends the program"),
    (
        "fail",
        "stops the program with its arguments as the message",
    ),
    ("http.serve", "serves until it is stopped"),
];

/// The types a parameter's table admits and its body refuses, with the
/// rule that refuses them. Every line is a rule that a type annotation
/// cannot write: it looks inside the value, or it is a rule of its own
/// with its own error.
const REFUSED: &[(&str, &str, &[&str], &str)] = &[
    (
        "get",
        "k",
        NOT_STR,
        "a map key is a string, wherever it is used: E0514 (D13)",
    ),
    (
        "put",
        "k",
        NOT_STR,
        "a map key is a string, wherever it is used: E0514 (D13)",
    ),
    (
        "remove",
        "k",
        NOT_STR,
        "a map key is a string, wherever it is used: E0514 (D13)",
    ),
    (
        "json.stringify",
        "x",
        &[
            "sym", "dur", "tuple", "range", "fn", "Ok", "Err", "tag", "atom", "sender", "receiver",
            "task", "scope", "file", "time", "module",
        ],
        "JSON types only, looked for inside the value too: E0513 (D80)",
    ),
    (
        "atom",
        "x",
        HANDLES,
        "an atom holds no handle, looked for inside the value too: E0708",
    ),
    (
        "reset",
        "x",
        HANDLES,
        "an atom holds no handle, looked for inside the value too: E0708",
    ),
    (
        "path.join",
        "parts",
        NOT_STR,
        "the elements of `...rest` have no annotation (D161): the body checks each",
    ),
];

/// Every type but `str`.
const NOT_STR: &[&str] = &[
    "int", "float", "bool", "nil", "sym", "dur", "list", "map", "tuple", "range", "fn", "Ok",
    "Err", "tag", "atom", "sender", "receiver", "task", "scope", "file", "time", "module",
];

/// The values that are handles: a task, a scope, an atom, a channel's
/// end, a file.
const HANDLES: &[&str] = &["atom", "sender", "receiver", "task", "scope", "file"];

#[test]
fn a_builtin_takes_every_type_its_table_admits() {
    let spec = fung_front::builtins::builtins();
    // (the name it is called by, its parameters)
    let mut functions: Vec<(String, &str)> = Vec::new();
    for name in spec.prelude_names() {
        if let Some(list) = spec.prelude_signature(&name) {
            functions.push((name, list));
        }
    }
    // the modules that hand their bridge's functions on as they are
    for module in ["fs", "path", "json", "time", "regex"] {
        let bridge = format!("_native.{module}");
        for name in &spec.modules[&bridge] {
            // what the module wraps in a function of its own
            if matches!((module, name.as_str()), ("fs", "close" | "temp_dir")) {
                continue;
            }
            let list = spec.module_signature(&bridge, name).expect("a function");
            functions.push((format!("{module}.{name}"), list));
        }
    }
    for module in ["conc", "http"] {
        for name in &spec.modules[module] {
            let list = spec.module_signature(module, name).expect("a function");
            functions.push((format!("{module}.{name}"), list));
        }
    }
    for (name, _) in SKIPPED {
        assert!(
            functions.iter().any(|(f, _)| f == name),
            "`{name}` is skipped and is no function"
        );
    }
    let listed: BTreeSet<(String, String, String)> = REFUSED
        .iter()
        .flat_map(|(f, p, types, _)| {
            types
                .iter()
                .map(|t| (f.to_string(), p.to_string(), t.to_string()))
        })
        .collect();
    let tmp = temp_dir();
    let mut refused: BTreeSet<(String, String, String)> = BTreeSet::new();
    let mut params = 0;
    for (callee, list) in &functions {
        if SKIPPED.iter().any(|(name, _)| name == callee) {
            continue;
        }
        let sig = Sig::parse(list);
        for (i, p) in sig.params.iter().enumerate() {
            params += 1;
            for ty in admitted(p) {
                let key = (callee.clone(), p.name.clone(), ty);
                let tries = match listed.contains(&key) {
                    true => TRIES_LISTED,
                    false => TRIES,
                };
                if !admits(callee, &sig, i, &key.2, &tmp, tries) {
                    refused.insert(key);
                }
            }
        }
    }
    assert!(params > 200, "{params} parameters");
    let show = |set: Vec<&(String, String, String)>| -> String {
        let mut lines: Vec<String> = Vec::new();
        for (f, p, t) in set {
            match lines.last_mut() {
                Some(line) if line.starts_with(&format!("{f}({p}): ")) => {
                    line.push_str(&format!(", {t}"));
                }
                _ => lines.push(format!("{f}({p}): {t}")),
            }
        }
        lines.join("\n")
    };
    let unlisted: Vec<_> = refused.difference(&listed).collect();
    assert!(
        unlisted.is_empty(),
        "the table admits these types and no call with one returned: write the type in the table, or list the rule in `REFUSED`\n{}",
        show(unlisted)
    );
    let stale: Vec<_> = listed.difference(&refused).collect();
    assert!(
        stale.is_empty(),
        "`REFUSED` lists these and a call with one returned\n{}",
        show(stale)
    );
}
