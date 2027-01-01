//! The accumulation and tail-recursion shapes that would go quadratic with
//! full copies must finish 20,000 elements in well under 0.3 s. Release
//! builds only: a debug build is
//! too slow to say anything about the data structures.
#![cfg(not(debug_assertions))]

mod common;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::{Reaped, fung_bin};

/// One timing test at a time: they run as threads of one process, and a
/// heavy neighbour (2,000 connections, 20,000 tasks, a large compile)
/// slowed a 0.3 s measurement past its limit on a three-core CI runner.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    // A failed assertion in another test poisons the lock; the `()` it
    // guards cannot be left inconsistent, so go on.
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

const LIMIT: Duration = Duration::from_millis(300);

/// The waits before a measurement is taken again: the second and the
/// third of at most three.
const WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// Takes a measurement again, up to three times in all, until one
/// passes: the one that passed, or the last. A shared CI runner stalls
/// for a moment now and then: in one macOS run two cases that take 0.17
/// and 0.12 s took 0.43 and 0.45 s, one after the other, and the case
/// after them its usual time. A stall only adds time, so what is slow by
/// itself is slow in every measurement and fails as before. A stall
/// lasts longer than a measurement, though, so the next one waits first
/// (`WAITS`): taken at once it would sit in the same stall.
fn tried<T>(measure: impl FnMut() -> T, passes: impl Fn(&T) -> bool) -> T {
    retried(measure, passes, std::thread::sleep)
}

/// `tried` with the pause given: the tests of it wait for nothing.
fn retried<T>(
    mut measure: impl FnMut() -> T,
    passes: impl Fn(&T) -> bool,
    mut pause: impl FnMut(Duration),
) -> T {
    let mut got = measure();
    for wait in WAITS {
        if passes(&got) {
            break;
        }
        eprintln!("  over the limit: measuring again in {wait:?}");
        pause(wait);
        got = measure();
    }
    got
}

/// `tried` for a time that must stay under `limit`.
fn within<T>(limit: Duration, measure: impl FnMut() -> (T, Duration)) -> (T, Duration) {
    tried(measure, |(_, took)| *took < limit)
}

/// `retried` over measurements that took `times` milliseconds, judged
/// against `LIMIT`: the time that counted and the pauses taken.
fn replay(times: &[u64]) -> (Duration, Vec<Duration>) {
    let mut times = times.iter().map(|&ms| Duration::from_millis(ms));
    let mut waits = Vec::new();
    let took = retried(
        || times.next().expect("measured more often than expected"),
        |took| *took < LIMIT,
        |wait| waits.push(wait),
    );
    assert_eq!(times.next(), None, "a measurement was not taken");
    (took, waits)
}

#[test]
fn a_measurement_that_passes_is_taken_once() {
    assert_eq!(replay(&[100]), (Duration::from_millis(100), vec![]));
}

#[test]
fn a_slow_measurement_is_taken_again_after_a_pause() {
    assert_eq!(
        replay(&[900, 100]),
        (Duration::from_millis(100), vec![WAITS[0]])
    );
    assert_eq!(
        replay(&[900, 800, 100]),
        (Duration::from_millis(100), WAITS.to_vec())
    );
}

#[test]
fn what_is_slow_every_time_fails_after_three_measurements() {
    let (took, waits) = replay(&[900, 700, 800]);
    assert!(took >= LIMIT, "{took:?}");
    assert_eq!(waits, WAITS);
}

/// `(name, source, expected output)`.
const CASES: &[(&str, &str, &str)] = &[
    (
        "map put fold",
        "m = fold(0..20000, {}, (acc, i) => put(acc, str(i), i))\nprint(len(m))",
        "20000\n",
    ),
    (
        "map put again",
        "m = fold(0..20000, {}, (acc, i) => put(acc, str(i % 5000), i))\nprint(len(m))",
        "5000\n",
    ),
    (
        "list append",
        "xs = fold(0..20000, [], (acc, i) => acc + [i])\nprint(len(xs))",
        "20000\n",
    ),
    (
        "list prepend",
        "xs = fold(0..40000, [], (acc, i) => [i] + acc)\nprint(len(xs), xs[0], last(xs))",
        "40000 39999 0\n",
    ),
    (
        "prepend a pair to a slice",
        "base = map(0..20000, x => x)\nxs = fold(0..20000, base, (acc, i) => [i, i] + acc[1..])\nprint(len(xs), xs[0])",
        "40000 19999\n",
    ),
    (
        "send many views of one vector",
        "(tx, rx) = channel(1)\n(t2, _r2) = channel(1)\nbig = map(0..200000, i => i) + [t2]\nvs = map(0..4000, i => big[i..])\nsend(tx, vs)\nprint(len(recv(rx)!))",
        "4000\n",
    ),
    (
        "rest pattern",
        "fn count(xs, acc) = match xs:\n  [] => acc\n  [_, ...rest] => count(rest, acc + 1)\n;;\nprint(count(map(0..20000, x => x), 0))",
        "20000\n",
    ),
    (
        "a queue in an atom",
        "q = atom(map(0..100000, x => x))\neach(0..2000, _ => swap(q, xs => xs[1..]))\nprint(len(deref(q)))",
        "98000\n",
    ),
    (
        "discard slices of a long list",
        // each pass counts in an atom: a pass with no effect is E0234 (D175)
        "fn id(v) = v\nxs = map(0..100000, x => x)\nseen = atom(0)\nfor i in 0..2000:\n  _ = id(xs[i..])\n  swap(seen, n => n + 1)\n;;\neach(0..2000, fn(i):\n  swap(seen, n => n + 1)\n  xs[..i + 50000]\n;;)\nprint(len(xs), deref(seen))",
        "100000 4000\n",
    ),
    (
        "show and compare a deep list",
        "d = fold(1..=100000, [], (acc, _) => [acc])\ne = fold(1..=100000, [], (acc, _) => [acc])\nprint(len(str(d)), d == e, d < e, len(unique([d, e])))",
        "200002 true false 1\n",
    ),
    (
        "slice tail",
        "fn go(ys, acc) = len(ys) == 0 then acc else go(ys[1..], acc + 1)\nprint(go(map(0..20000, x => x), 0))",
        "20000\n",
    ),
    (
        "index a long string",
        "s = repeat(\"\u{e9}\", 1000000)\nprint(fold(0..200, 0, (n, i) => n + len(s[i] + s[i..i + 2])))",
        "600\n",
    ),
    (
        "a shared list equals itself",
        "x = fold(0..24, [1], (a, _) => [a, a])\nprint(x == x, [x] == [x])",
        "true true\n",
    ),
    (
        "a list used as a stack",
        "base = map(0..20000, x => x)\nprint(len(fold(0..20000, base, (s, i) => s[..len(s) - 1] + [i])))",
        "20000\n",
    ),
    (
        "unique",
        "print(len(unique(map(0..20000, x => x % 7000))))",
        "7000\n",
    ),
    (
        "grow a string",
        "print(len(fold(0..100000, \"\", (s, _i) => s + \"x\")), len(fold(0..50000, \"\", (s, _i) => s + \"\u{ac00}\")))",
        "100000 50000\n",
    ),
    (
        "small slices of a long list",
        "xs = map(0..50000, i => i)\nprint(fold(0..50000, 0, (n, i) => n + len(xs[i..])))",
        "1250025000\n",
    ),
    (
        "each character of a long non-ASCII string",
        "s = repeat(\"\u{ac00}b\", 25000)\nprint(fold(0..50000, 0, (n, i) => n + byte_len(s[i])))",
        "100000\n",
    ),
    (
        "eat a string by slices",
        "fn eat(s, acc) = s == \"\" then acc else eat(s[1..], acc + 1)\nprint(eat(repeat(\"a\", 200000), 0), eat(repeat(\"\u{d55c}\", 100000), 0))",
        "200000 100000\n",
    ),
    (
        // VA72: one byte outside UTF-8 at the far end, or at the near one
        "eat a string that is not UTF-8 by slices",
        "fn eat(s, n) = s == \"\" then n else eat(s[index_of(s, \"\\n\") + 1..], n + 1)\nline = \"2026-11-15 GET /index.html 200 ok\\n\"\nprint(eat(repeat(line, 40000) + \"caf\\xe9\\n\", 0), eat(\"caf\\xe9\\n\" + repeat(line, 40000), 0))",
        "40001 40001\n",
    ),
    (
        // VA73: what a trim keeps is a piece of the string, not a copy
        "split words with trim_left",
        "fn words(s, n):\n  t = trim_left(s)\n  if t == \"\": return n ;;\n  words(t[(index_of(t, \" \") ~ len(t))..], n + 1)\n;;\nprint(words(repeat(\"GET  \", 100000), 0), words(repeat(\"\u{d55c}\u{ae00}  \", 100000), 0), words(repeat(\"GET  \", 100000) + \"\\xe9\", 0))",
        "100000 100000 100001\n",
    ),
    (
        "eat a string from its end",
        "fn eat(s, acc) = s == \"\" then acc else eat(s[..len(s) - 1], acc + 1)\nprint(eat(repeat(\"\u{d55c}\", 100000), 0))",
        "100000\n",
    ),
    (
        "index a non-ASCII string backwards and both ways",
        "s = repeat(\"\u{d55c}b\", 50000)\nn = len(s)\nprint(fold(0..n, 0, (c, i) => c + byte_len(s[n - 1 - i])), all(0..n // 2, i => byte_len(s[i]) + byte_len(s[n - 1 - i]) == 4))",
        "200000 true\n",
    ),
    (
        // VA84: a string that is not UTF-8 is walked back from its end and
        // from the last place looked up, as a valid one is
        "take lines off the end of a string that is not UTF-8",
        "fn start_of_last(s, i) = i == 0 or s[i - 1] == \"\\n\" then i else start_of_last(s, i - 1)\nfn walk(s, n):\n  if s == \"\": return n ;;\n  body = s[..len(s) - 1]\n  at = start_of_last(body, len(body))\n  walk(s[..at], n + 1)\n;;\nprint(walk(\"caf\\xe9\\n\" + repeat(\"2026-12-29 GET /index.html 200 ok\\n\", 20000), 0))",
        "20001\n",
    ),
    (
        // Twice the valid case above: a walk of a few characters from a
        // mark must read a few bytes, not check a whole window of them.
        "index a string that is not UTF-8 backwards and both ways",
        "s = \"\\xe9\" + repeat(\"\u{d55c}b\", 100000)\nn = len(s)\nprint(fold(0..n, 0, (c, i) => c + byte_len(s[n - 1 - i])), all(0..n // 2, i => byte_len(s[i]) + byte_len(s[n - 1 - i]) >= 2))",
        "400001 true\n",
    ),
    (
        "search non-ASCII text that has no match",
        "big = repeat(\"\u{ac00}\u{b098}\u{b2e4}\u{b77c}\", 125000)\nprint(fold(0..1000, 0, (a, _) => a + (index_of(big, \"zz\") ~ 1)))",
        "1000\n",
    ),
    (
        "eat a long list from either end",
        "fn front(xs, acc) = xs == [] then acc else front(xs[1..], acc + 1)\nfn back(xs, acc) = xs == [] then acc else back(xs[..len(xs) - 1], acc + 1)\nprint(front(map(0..200000, i => i), 0), back(map(0..200000, i => i), 0))",
        "200000 200000\n",
    ),
    (
        "walk a list and its slice",
        "xs = map(0..200000, x => x)\nprint(fold(xs, 0, (a, _x) => a + 1) + fold(xs[1..], 0, (a, _x) => a + 1))",
        "399999\n",
    ),
];

/// Runs `src` with `fung -e` and returns its standard output and the time
/// the whole process took.
fn run(src: &str) -> (String, Duration) {
    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_fung"))
        .args(["-e", src])
        .output()
        .unwrap();
    let took = start.elapsed();
    assert!(
        out.status.success(),
        "{src}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (String::from_utf8_lossy(&out.stdout).into_owned(), took)
}

/// `run` for a program too long for one argument (Linux allows 128 KiB):
/// from a file, removed afterwards.
fn run_file(name: &str, src: &str) -> (String, Duration) {
    let path = std::env::temp_dir().join(format!("fung-perf-{name}-{}.fung", std::process::id()));
    std::fs::write(&path, src).unwrap();
    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_fung"))
        .arg(&path)
        .output()
        .unwrap();
    let took = start.elapsed();
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (String::from_utf8_lossy(&out.stdout).into_owned(), took)
}

#[test]
fn collections_stay_linear() {
    let _serial = serial();
    let mut slow = Vec::new();
    for (name, src, want) in CASES {
        run(src); // warm-up: the first run pays for loading the binary
        let (out, took) = within(LIMIT, || run(src));
        eprintln!("{name:<14} {took:?}");
        assert_eq!(out, *want, "{name}");
        if took > LIMIT {
            slow.push(format!("{name} took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// A state taken apart by a `match` whose arm extends a string: the dead
/// subject must not keep the string shared, or every `+` and `"${…}"`
/// copies it and the fold is quadratic (VM60, D182). 200,000 steps each,
/// in the four shapes that were slow: a tuple state, a map state with
/// interpolation, a tag state machine and a `fold` lambda whose body is
/// the `match`. Measured on an Apple M-series release build: about 0.08 s
/// each, and 4.6 s for the first when the subject is kept.
#[test]
fn a_dead_match_subject_does_not_slow_appending() {
    let _serial = serial();
    const CASES: &[(&str, &str, &str)] = &[
        (
            "tuple state",
            "fn step(st, x):\n  match st:\n    (text, n) => (text + \"line ${x}\\n\", n + 1)\n  ;;\n;;\n\
             (out, count) = fold(0..200000, (\"\", 0), step)\nprint(len(out), count)",
            "2288890 200000\n",
        ),
        (
            "map state",
            "fn step(st, x) = match st:\n  {text, n} => {text: \"${text}line ${x}\\n\", n: n + 1}\n;;\n\
             out = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(out.text), out.n)",
            "2288890 200000\n",
        ),
        (
            "tag state",
            "fn step(st, ch) = match st:\n  Normal(buf) => ch == \"#\" then Skip(buf) else Normal(buf + ch)\n  \
             Skip(buf) => ch == \"\\n\" then Normal(buf + ch) else Skip(buf)\n;;\n\
             text = repeat(\"ab # c\\n\", 30000)\n\
             out = match fold(chars(text), Normal(\"\"), step): Normal(b) => b; Skip(b) => b ;;\nprint(len(out))",
            "120000\n",
        ),
        (
            "lambda body",
            "(out, count) = fold(0..200000, (\"\", 0), (st, x) => match st: (text, n) => (text + \"line ${x}\\n\", n + 1) ;;)\n\
             print(len(out), count)",
            "2288890 200000\n",
        ),
    ];
    let mut slow = Vec::new();
    for (name, src, want) in CASES {
        run_file("append", src); // warm-up
        let (out, took) = within(LIMIT, || run_file("append", src));
        eprintln!("{name:<14} {took:?}");
        assert_eq!(out, *want, "{name}");
        if took > LIMIT {
            slow.push(format!("{name} took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// Appending to a string that another value holds too is linear as well
/// (VM65, D192): the text of a state map or list read by `st.text` while
/// `st` is still needed, `put` on the map that holds it, an interpolation
/// that starts with it, a tail-call loop, an atom, the old text read
/// before it is added to, and text with characters outside ASCII. The
/// long text is not copied: the piece goes on a tail the grown texts
/// share, and the bytes are laid out by the first read. 200,000 steps
/// each. Measured on an Apple M-series release build: about 0.08 s each,
/// and 4.5 to 4.9 s when the text is copied at every step.
#[test]
fn appending_to_a_string_another_value_holds_stays_linear() {
    let _serial = serial();
    const CASES: &[(&str, &str, &str)] = &[
        (
            "map literal",
            "fn step(st, x) = {text: st.text + \"line ${x}\\n\", n: st.n + 1}\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(r.text), r.n)",
            "2288890 200000\n",
        ),
        (
            "put",
            "fn step(st, x) = put(st, \"text\", st.text + \"line ${x}\\n\")\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(r.text), r.n)",
            "2288890 0\n",
        ),
        (
            "interpolation",
            "fn step(st, x) = {text: \"${st.text}line ${x}\\n\", n: st.n + 1}\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(r.text), r.n)",
            "2288890 200000\n",
        ),
        (
            "list state",
            "fn step(st, x) = [st[0] + \"line ${x}\\n\", st[1] + 1]\n\
             r = fold(0..200000, [\"\", 0], step)\nprint(len(r[0]), r[1])",
            "2288890 200000\n",
        ),
        (
            "tail loop",
            "fn go(i, st) = i == 200000 then st else go(i + 1, {out: st.out + \"line ${i}\\n\", errors: st.errors})\n\
             r = go(0, {out: \"\", errors: 0})\nprint(len(r.out), r.errors)",
            "2288890 0\n",
        ),
        (
            "bound first",
            "fn step(st, x):\n  text = st.text + \"line ${x}\\n\"\n  {text: text, n: st.n + 1}\n;;\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(r.text), r.n)",
            "2288890 200000\n",
        ),
        (
            "atom",
            "a = atom(\"\")\nfor i in 0..200000:\n  _ = swap(a, s => s + \"line ${i}\\n\")\n;;\nprint(len(deref(a)))",
            "2288890\n",
        ),
        (
            "two pieces",
            "fn step(st, x) = {text: st.text + \"line \" + \"${x}\\n\", n: st.n + 1}\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(r.text), r.n)",
            "2288890 200000\n",
        ),
        (
            "old text read",
            "fn step(st, x) = {text: st.text + \"line ${x}\\n\", n: st.n + (ends_with(st.text, \"\\n\") then 1 else 0)}\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(len(r.text), r.n)",
            "2288890 199999\n",
        ),
        (
            "not ascii",
            "fn step(st, x) = {text: st.text + \"\u{c904} ${x}\\n\", n: st.n + 1}\n\
             r = fold(0..200000, {text: \"\", n: 0}, step)\nprint(byte_len(r.text), r.text[len(r.text) - 9..], r.n)",
            "2088890 \u{c904} 199999\n 200000\n",
        ),
    ];
    let mut slow = Vec::new();
    for (name, src, want) in CASES {
        run_file("held", src); // warm-up
        let (out, took) = within(LIMIT, || run_file("held", src));
        eprintln!("{name:<14} {took:?}");
        assert_eq!(out, *want, "{name}");
        if took > LIMIT {
            slow.push(format!("{name} took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// `l == nil` on a linked list of tuples asks whether both sides hold a
/// function (D116): the side that holds nothing answers first, so the
/// list is not walked at every step (VA76). 40,000 nodes followed with
/// `==`, and a list of 30 rows of 30 compared with `nil` 40,000 times.
/// Measured on an Apple M-series release build: about 0.01 s, and 3.9 s
/// for the first when the left side is walked first.
#[test]
fn comparing_with_nil_does_not_walk_the_other_side() {
    let _serial = serial();
    const CASES: &[(&str, &str, &str)] = &[
        (
            "linked list",
            "fn cons(n, acc) = n == 0 then acc else cons(n - 1, (n, acc))\n\
             fn length(l, n) = l == nil then n else match l: (_, rest) => length(rest, n + 1) ;;\n\
             print(length(cons(40000, nil), 0))",
            "40000\n",
        ),
        (
            "nil on the left",
            "fn cons(n, acc) = n == 0 then acc else cons(n - 1, (n, acc))\n\
             fn length(l, n) = nil == l then n else match l: (_, rest) => length(rest, n + 1) ;;\n\
             print(length(cons(40000, nil), 0))",
            "40000\n",
        ),
        (
            "wide grid",
            "grid = map(0..30, r => map(0..30, c => (r, c)))\n\
             print(len(filter(0..40000, i => grid != nil and i != -1)))",
            "40000\n",
        ),
    ];
    let mut slow = Vec::new();
    for (name, src, want) in CASES {
        run_file("eqnil", src); // warm-up
        let (out, took) = within(LIMIT, || run_file("eqnil", src));
        eprintln!("{name:<16} {took:?}");
        assert_eq!(out, *want, "{name}");
        if took > LIMIT {
            slow.push(format!("{name} took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// `regex.find_all` over 1,000,000 characters of multibyte text with
/// 100,000 matches: rune positions must not be recounted from the start of
/// the subject for every match (a cursor keeps the count), and the whole
/// program
/// must finish within a second. Measured on an Apple M-series release
/// build: about 0.06 s with the cursor, about 8 s when it recounts from
/// the start for every match.
#[test]
fn regex_find_all_stays_linear() {
    let _serial = serial();
    let src = "import regex\ns = repeat(\"가나다라 마바 1 \", 100000)\nms = regex.find_all(s, `\\d`)\nprint(len(s), len(ms), last(ms).end)";
    run(src);
    let (out, took) = within(Duration::from_secs(1), || run(src));
    eprintln!("regex find_all {took:?}");
    assert_eq!(out, "1000000 100000 999999\n");
    assert!(
        took < Duration::from_secs(1),
        "find_all over 1,000,000 characters took {took:?}"
    );
}

/// A program with 32,768 distinct constants compiles in well under a
/// second: the constant pool finds an equal constant by a hash index, not
/// by comparing with every earlier one (that took about 1.3 s here, and a
/// REPL input defining 65,537 globals about 5 s, timing out on a slow CI
/// runner).
#[test]
fn many_constants_compile_in_linear_time() {
    let _serial = serial();
    let items: Vec<String> = (0..32_768).map(|i| format!("str({i})")).collect();
    let src = format!("print(len([{}]))", items.join(", "));
    run_file("consts", &src);
    let (out, took) = within(Duration::from_millis(500), || run_file("consts", &src));
    eprintln!("many constants {took:?}");
    assert_eq!(out, "32768\n");
    assert!(
        took < Duration::from_millis(500),
        "32,768 constants took {took:?}"
    );
}

/// A `match` of 8,000 literal arms, and one arm of 8,000 alternatives,
/// compile in linear time (FE84): whether an earlier arm covers an arm
/// is looked up by the literal, not asked of every earlier arm (4,000
/// string arms took 2.1 s here).
#[test]
fn many_literal_arms_compile_in_linear_time() {
    let _serial = serial();
    let arms: Vec<String> = (0..8000).map(|i| format!("  \"k{i}\" => {i}")).collect();
    let alts: Vec<String> = (0..8000).map(|i| format!("{i}")).collect();
    let src = format!(
        "fn code(s) = match s:\n{}\n  _ => -1\n;;\nfn known(n) = match n:\n  {} => true\n  _ => false\n;;\nprint(code(\"k7999\"), code(\"x\"), known(7999), known(-1))",
        arms.join("\n"),
        alts.join(" | ")
    );
    run_file("arms", &src);
    let (out, took) = within(Duration::from_millis(500), || run_file("arms", &src));
    eprintln!("many literal arms {took:?}");
    assert_eq!(out, "7999 -1 true false\n");
    assert!(
        took < Duration::from_millis(500),
        "8,000 literal arms took {took:?}"
    );
}

/// A `match` of 8,000 tuple, list, map or tag arms that differ in a
/// literal part compiles in linear time (FE88): the earlier arms that
/// could cover an arm are found by that part, not asked one by one
/// (10,000 tuple arms took 7.7 s here, 20,000 map arms 52 s).
#[test]
fn many_structured_arms_compile_in_linear_time() {
    let _serial = serial();
    // a shape: its name, the arm for a number, the value that reaches
    // the last arm, and what that arm gives
    type Arm = fn(usize) -> String;
    let shapes: [(&str, Arm, &str, &str); 8] = [
        // the first literal part is the same in every arm: the arms are
        // found by a part that tells them apart
        (
            "tuple with a shared first part",
            |i| format!("  ('op, {i}, y) => y + {i}"),
            "('op, 7999, 1)",
            "8000",
        ),
        (
            "map with a shared first part",
            |i| format!("  {{kind: \"user\", id: {i}, v}} => v + {i}"),
            "{kind: \"user\", id: 7999, v: 1}",
            "8000",
        ),
        (
            "result with a shared first part",
            |i| format!("  Ok((1, {i})) => {i} + 1"),
            "Ok((1, 7999))",
            "8000",
        ),
        (
            "tuple",
            |i| format!("  ({i}, y) => y + {i}"),
            "(7999, 1)",
            "8000",
        ),
        (
            "list",
            |i| format!("  [{i}, ...rest] => len(rest) + {i}"),
            "[7999, 1]",
            "8000",
        ),
        (
            "map",
            |i| format!("  {{kind: \"k{i}\", v}} => v + {i}"),
            "{kind: \"k7999\", v: 1}",
            "8000",
        ),
        (
            "tag",
            |i| format!("  Op({i}, y) => y + {i}"),
            "Op(7999, 1)",
            "8000",
        ),
        (
            "nested",
            |i| format!("  (y, (\"k{i}\", _)) => y + {i}"),
            "(1, (\"k7999\", nil))",
            "8000",
        ),
    ];
    let mut slow = Vec::new();
    for (name, arm, subject, want) in shapes {
        let arms: Vec<String> = (0..8000).map(arm).collect();
        let src = format!(
            "fn pick(s) = match s:\n{}\n  _ => -1\n;;\nprint(pick({subject}), pick(nil))",
            arms.join("\n")
        );
        run_file("shapes", &src);
        let (out, took) = within(Duration::from_millis(500), || run_file("shapes", &src));
        eprintln!("8,000 {name} arms {took:?}");
        assert_eq!(out, format!("{want} -1\n"), "{name}");
        if took > Duration::from_millis(500) {
            slow.push(format!("8,000 {name} arms took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// A `match` of 8,000 arms with `|` alternatives compiles in linear
/// time (FE93, D189): an arm of alternatives is filed under each of
/// its alternatives, and what could cover a pattern with alternatives
/// is found by the pattern with the first of each taken (2,000 arms of
/// two alternatives took 3.1 s here, and with two `|` in a tuple 11.7 s
/// once every alternative was asked about, D189).
#[test]
fn many_arms_of_alternatives_compile_in_linear_time() {
    let _serial = serial();
    type Arm = fn(usize) -> String;
    let shapes: [(&str, Arm, &str, &str); 5] = [
        (
            "two-literal",
            |i| format!("  \"a{i}\" | \"b{i}\" => {i}"),
            "\"b7999\"",
            "7999",
        ),
        (
            "four-literal",
            |i| format!("  \"a{i}\" | \"b{i}\" | \"c{i}\" | \"d{i}\" => {i}"),
            "\"d7999\"",
            "7999",
        ),
        (
            "tuple with one `|`",
            |i| format!("  (\"GET\" | \"HEAD\", \"/p{i}\") => {i}"),
            "(\"HEAD\", \"/p7999\")",
            "7999",
        ),
        (
            "tuple with two `|`",
            |i| format!("  (\"GET\" | \"HEAD\", \"/p{i}\" | \"/q{i}\") => {i}"),
            "(\"HEAD\", \"/q7999\")",
            "7999",
        ),
        (
            "tuple `|` tuple",
            |i| format!("  ('a, {i}) | ('b, {i}) => {i}"),
            "('b, 7999)",
            "7999",
        ),
    ];
    let mut slow = Vec::new();
    for (name, arm, subject, want) in shapes {
        let arms: Vec<String> = (0..8000).map(arm).collect();
        let src = format!(
            "fn pick(s) = match s:\n{}\n  _ => -1\n;;\nprint(pick({subject}), pick(nil))",
            arms.join("\n")
        );
        run_file("alts", &src);
        let (out, took) = within(Duration::from_millis(500), || run_file("alts", &src));
        eprintln!("8,000 {name} arms {took:?}");
        assert_eq!(out, format!("{want} -1\n"), "{name}");
        if took > Duration::from_millis(500) {
            slow.push(format!("8,000 {name} arms took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// A `match` of 32,000 arms that differ in their shape alone (a tag's
/// name, a map's keys) compiles in linear time (FE100): an arm without
/// a literal part is filed under its shape, as one with a literal part
/// is under the literal, so what could cover an arm is found either way
/// (32,000 arms that bind a tag's value took 1.9 s here, open maps
/// 4.1 s, two tags joined by `|` 22.5 s; arms with a literal 0.1 s).
#[test]
fn many_arms_told_apart_by_shape_compile_in_linear_time() {
    let _serial = serial();
    type Arm = fn(usize) -> String;
    let shapes: [(&str, Arm, &str, &str); 9] = [
        (
            "tag that binds",
            |i| format!("  T{i}(v) => v + {i}"),
            "T31999(1)",
            "32000",
        ),
        (
            "tag of two",
            |i| format!("  T{i}(a, b) => a + b + {i}"),
            "T31999(1, 0)",
            "32000",
        ),
        (
            "open map",
            |i| format!("  {{k{i}: v, ...}} => v + {i}"),
            "{k31999: 1, other: 0}",
            "32000",
        ),
        (
            "closed map",
            |i| format!("  {{k{i}: v}} => v + {i}"),
            "{k31999: 1}",
            "32000",
        ),
        (
            "tag in a tuple",
            |i| format!("  (x, T{i}(y)) => x + y + {i}"),
            "(1, T31999(0))",
            "32000",
        ),
        (
            "map in a tuple",
            |i| format!("  (x, {{k{i}: y, ...}}) => x + y + {i}"),
            "(1, {k31999: 0})",
            "32000",
        ),
        (
            "tag in a list",
            |i| format!("  [T{i}(v), ...rest] => v + len(rest) + {i}"),
            "[T31999(1), 0, 0]",
            "32002",
        ),
        (
            "tag in a tag",
            |i| format!("  Ok(T{i}(v)) => v + {i}"),
            "Ok(T31999(1))",
            "32000",
        ),
        (
            "tag `|` tag",
            |i| format!("  A{i}(v) | B{i}(v) => v + {i}"),
            "B31999(1)",
            "32000",
        ),
    ];
    let mut slow = Vec::new();
    for (name, arm, subject, want) in shapes {
        let arms: Vec<String> = (0..32000).map(arm).collect();
        let src = format!(
            "fn pick(s) = match s:\n{}\n  _ => -1\n;;\nprint(pick({subject}), pick(nil))",
            arms.join("\n")
        );
        run_file("bare", &src);
        let (out, took) = within(Duration::from_secs(1), || run_file("bare", &src));
        eprintln!("32,000 {name} arms {took:?}");
        assert_eq!(out, format!("{want} -1\n"), "{name}");
        if took > Duration::from_secs(1) {
            slow.push(format!("32,000 {name} arms took {took:?}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

/// A chain of 6,000 `~` compiles in linear time: whether the right side
/// of a `~` is reached is asked of its left side without walking the
/// chain under it again (0.28 s when it did).
#[test]
fn a_long_coalesce_chain_compiles_in_linear_time() {
    let _serial = serial();
    let names: Vec<String> = (0..6000).map(|i| format!("env(\"B{i}\")")).collect();
    let src = format!("x = {} ~ \"d\"\nprint(x)", names.join(" ~ "));
    run_file("coalesce", &src);
    let (out, took) = within(Duration::from_millis(150), || run_file("coalesce", &src));
    eprintln!("6,000 `~` {took:?}");
    assert_eq!(out, "d\n");
    assert!(took < Duration::from_millis(150), "6,000 `~` took {took:?}");
}

/// A function of 4,000 locals and 4,000 early returns compiles in linear
/// time (VM58): a `return` marks every local dead at once, not one by
/// one (1.8 s here).
#[test]
fn many_locals_and_returns_compile_in_linear_time() {
    let _serial = serial();
    let n = 4000;
    let locals: Vec<String> = (0..n).map(|i| format!("  x{i} = a + {i}")).collect();
    let returns: Vec<String> = (0..n)
        .map(|i| format!("  if a == {i}: return x{i} ;;"))
        .collect();
    let src = format!(
        "fn pick(a):\n{}\n{}\n  nil\n;;\nprint(pick(0), pick(3999), pick(5000))",
        locals.join("\n"),
        returns.join("\n")
    );
    run_file("returns", &src);
    let (out, took) = within(Duration::from_millis(500), || run_file("returns", &src));
    eprintln!("many locals and returns {took:?}");
    assert_eq!(out, "0 7998 nil\n");
    assert!(
        took < Duration::from_millis(500),
        "4,000 locals and returns took {took:?}"
    );
}

/// A chain of 16,000 operators compiles in linear time: constant folding
/// looks at each operator once, bottom up, instead of walking its whole
/// left chain again at every operator (VM18: about 1.3 s here, against
/// about 0.02 s once).
#[test]
fn a_long_operator_chain_compiles_in_linear_time() {
    let _serial = serial();
    for (name, op, want) in [("sum", "+", "16000\n"), ("product", "*", "1\n")] {
        let chain = vec!["x"; 16_000].join(&format!(" {op} "));
        let src = format!("fn f(x) = {chain}\nprint(f(1))");
        run_file(name, &src);
        let (out, took) = within(Duration::from_millis(300), || run_file(name, &src));
        eprintln!("16,000 operators ({name}) {took:?}");
        assert_eq!(out, want);
        assert!(
            took < Duration::from_millis(300),
            "16,000 operators ({name}) took {took:?}"
        );
    }
}

/// Whether 20,000 functions that call one another in a chain have an
/// effect is worked out in linear time: a body is looked at again only
/// when what it calls changed (D141: going over every body until nothing
/// changed took about 11 s here, an effect moving a step or two a round).
/// Linear is about 170 ms here and 500 ms on a busy CI runner, so the
/// bound is 2 s: far from both.
#[test]
fn a_long_call_chain_is_judged_in_linear_time() {
    let _serial = serial();
    let n = 20_000;
    for (name, first) in [("chain_effect", "print(x)"), ("chain_pure", "x + 1")] {
        // in both orders: each function calls the one before, or after
        for down in [true, false] {
            let mut src = String::new();
            for i in 0..n {
                let body = match (down, i) {
                    (true, 0) => first.to_string(),
                    (true, _) => format!("f{}(x)", i - 1),
                    (false, i) if i == n - 1 => first.to_string(),
                    (false, _) => format!("f{}(x)", i + 1),
                };
                src.push_str(&format!("fn f{i}(x) = {body}\n"));
            }
            let top = if down { n - 1 } else { 0 };
            src.push_str(&format!("_ = f{top}(1)\nprint(\"done\")\n"));
            run_file(name, &src);
            let (out, took) = within(Duration::from_secs(2), || run_file(name, &src));
            eprintln!("{n} chained functions ({name}, down: {down}) {took:?}");
            assert!(out.ends_with("done\n"), "{out}");
            assert!(
                took < Duration::from_secs(2),
                "{n} chained functions ({name}, down: {down}) took {took:?}"
            );
        }
    }
}

/// A function with 40,000 locals alive at once compiles in linear time:
/// the lifetime analysis changes one live set in place and keeps only
/// what each statement or branch lets go, instead of a copy of the live
/// set per statement (VM24: 30.7 s here, against about 0.1 s once).
#[test]
fn forty_thousand_live_locals_compile_in_linear_time() {
    let _serial = serial();
    let n = 40_000;
    let mut src = String::from("fn f():\n");
    for i in 0..n {
        src.push_str(&format!("  v{i} = {i}\n"));
    }
    let names: Vec<String> = (0..n).map(|i| format!("v{i}")).collect();
    src.push_str(&format!("  [{}]\n;;\nprint(len(f()))\n", names.join(", ")));
    run_file("live", &src);
    let (out, took) = within(Duration::from_secs(1), || run_file("live", &src));
    eprintln!("40,000 live locals {took:?}");
    assert_eq!(out, "40000\n");
    assert!(
        took < Duration::from_secs(1),
        "40,000 live locals took {took:?}"
    );
}

/// A literal nested 8,000 deep with a variable at the bottom compiles in
/// linear time: whether each level is a constant is found in the one
/// folding walk (VM25: each level walked all below it, 11.5 s here).
#[test]
fn a_deep_literal_with_a_variable_compiles_in_linear_time() {
    let _serial = serial();
    let items: Vec<String> = (0..20).map(|i| i.to_string()).collect();
    let mut lit = String::from("x");
    for _ in 0..8000 {
        lit = format!("[{}, {lit}]", items.join(", "));
    }
    let src = format!("fn f(x) = len({lit})\nprint(f(1))\n");
    run_file("nest", &src);
    let (out, took) = within(Duration::from_secs(1), || run_file("nest", &src));
    eprintln!("a literal 8,000 deep {took:?}");
    assert_eq!(out, "21\n");
    assert!(
        took < Duration::from_secs(1),
        "a literal 8,000 deep took {took:?}"
    );
}

/// A call with 4,095 named arguments binds them in time linear in the
/// pairs times the parameters: one pass finds and marks each slot (VM34:
/// a scan per pair before, 28 s here).
#[test]
fn four_thousand_named_arguments_bind_quickly() {
    let _serial = serial();
    let n = 4095;
    let params: Vec<String> = (0..n).map(|i| format!("a{i} = 0")).collect();
    let args: Vec<String> = (0..n).rev().map(|i| format!("a{i}: {i}")).collect();
    let names: Vec<String> = (0..n).map(|i| format!("a{i}")).collect();
    let src = format!(
        "fn f({}) = sum([{}])\nprint(f({}))\n",
        params.join(", "),
        names.join(", "),
        args.join(", ")
    );
    run_file("named", &src);
    let (out, took) = within(Duration::from_secs(1), || run_file("named", &src));
    eprintln!("4,095 named arguments {took:?}");
    assert_eq!(out, format!("{}\n", n * (n - 1) / 2));
    assert!(
        took < Duration::from_secs(1),
        "4,095 named arguments took {took:?}"
    );
}

/// `fung check` on `src`: its output and how long it took.
fn check_file(name: &str, src: &str) -> (std::process::Output, Duration) {
    let path = std::env::temp_dir().join(format!("fung-perf-{name}-{}.fung", std::process::id()));
    std::fs::write(&path, src).unwrap();
    let start = Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_fung"))
        .arg("check")
        .arg(&path)
        .output()
        .unwrap();
    let took = start.elapsed();
    let _ = std::fs::remove_file(&path);
    (out, took)
}

/// 8,000 undefined names among 8,000 names each get a "similar name"
/// help in about linear time: the names are indexed once instead of
/// measured against every name at every error (FE36: 26 s here before,
/// about 0.2 s after).
#[test]
fn similar_names_for_many_errors_stay_linear() {
    let _serial = serial();
    let n = 8_000;
    let mut src = String::new();
    for i in 0..n {
        src += &format!("v{i} = 1\n");
    }
    for i in 0..n {
        src += &format!("print(u{i})\n");
    }
    check_file("similar", &src);
    let (out, took) = within(Duration::from_secs(2), || check_file("similar", &src));
    eprintln!("8,000 undefined names {took:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.matches("error[E0204]").count(), n, "{}", &err[..500]);
    assert!(err.contains("help: a similar name exists: `v7999`"));
    assert!(
        took < Duration::from_secs(2),
        "8,000 undefined names took {took:?}"
    );
}

/// Three shapes that compiled in quadratic time (VM51) check in linear
/// time: a fold of string literals (each level kept a copy of its
/// partial string: 1.0 s and 6 GB for 100,000 here, now 0.15 s), a chain
/// of `~` (each branch found where it starts from its line's start:
/// 1.1 s, now 0.15 s) and errors on one line (each looked at the whole
/// line: about 5 s for 120,000, now about 1 s). A runner three times
/// slower than this machine failed fixed bounds, so the test asks what
/// "linear" means: twice the input takes well under the four times a
/// quadratic pass would (the best of two runs for the smaller input; the
/// larger one is measured again when it is over, as everywhere here).
#[test]
fn three_long_shapes_compile_in_linear_time() {
    let _serial = serial();
    let strings = |n: usize| {
        format!(
            "fn f() = {}\nprint(len(f()))\n",
            vec!["\"a\""; n].join(" + ")
        )
    };
    let coalesce = |n: usize| format!("fn f(x) = {}\nprint(f(1))\n", vec!["x"; n].join(" ~ "));
    let errors = |n: usize| {
        let names: Vec<String> = (0..n).map(|i| format!("u{i}")).collect();
        format!("print({})\n", names.join(", "))
    };
    type Make<'a> = &'a dyn Fn(usize) -> String;
    let shapes: [(&str, Make, bool, usize); 3] = [
        ("strings", &strings, true, 100_000),
        ("coalesce", &coalesce, true, 100_000),
        ("errors", &errors, false, 60_000),
    ];
    for (name, make, ok, n) in shapes {
        let time = |src: &str| {
            let (out, took) = check_file(name, src);
            assert_eq!(out.status.success(), ok, "{name}");
            took
        };
        let (small, large) = (make(n), make(2 * n));
        let one = time(&small).min(time(&small));
        let two = tried(|| time(&large), |two| *two < one * 3);
        eprintln!("{name}: {one:?} for {n}, {two:?} for twice that");
        assert!(
            two < one * 3,
            "{name}: {one:?} for {n}, {two:?} for {}",
            2 * n
        );
        assert!(two < Duration::from_secs(10), "{name} took {two:?}");
    }
}

/// 9,000 nested lambdas compile in linear time: desugar reads a function's
/// code for names only when it has both a pattern parameter and a default
/// (FE37: about 0.6 s here before, 0.03 s after).
#[test]
fn nested_lambdas_desugar_in_linear_time() {
    let _serial = serial();
    let params: String = (0..9_000).map(|i| format!("_x{i} => ")).collect();
    let src = format!("f = {params}_x0\nprint(f(1)(2)(3) != nil)\n");
    check_file("lambdas", &src);
    let (out, took) = within(Duration::from_millis(300), || check_file("lambdas", &src));
    eprintln!("9,000 nested lambdas {took:?}");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        took < Duration::from_millis(300),
        "9,000 nested lambdas took {took:?}"
    );
}

/// `fmt` aligns a run of 20,000 match arms in linear time: each line of
/// a run starts no run of its own (it took 6.8 s here when every arm
/// scanned the rest of the run again; now about 0.2 s with the pipes, so
/// 2 s tells the two apart on a slow runner).
#[test]
fn fmt_aligns_a_long_run_in_linear_time() {
    use std::io::Write;
    let _serial = serial();
    let mut src = String::from("x = match 1:\n");
    for i in 0..20_000 {
        src += &format!("  {i} => {i}\n");
    }
    src += ";;\n";
    let (out, took) = within(Duration::from_secs(2), || {
        let start = Instant::now();
        let mut child = Command::new(env!("CARGO_BIN_EXE_fung"))
            .args(["fmt", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(src.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (out, start.elapsed())
    });
    eprintln!("fmt 20,000 arms {took:?}");
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("\n  19999 => 19999\n"));
    assert!(took < Duration::from_secs(2), "20,000 arms took {took:?}");
}

/// 20,000 tasks wait at once, each on a rendezvous channel of its own,
/// until the entry sends to each (R1b: a task is no thread, so there is
/// no thread limit; the thread runtime before failed with E0801 on macOS,
/// past its 8,192 threads). Within 3 s.
#[test]
fn twenty_thousand_waiting_tasks() {
    let _serial = serial();
    let src = "fn worker(s):\n  (tx, rx) = channel()\n  t = spawn(s, () => recv(rx)!)\n  [tx, t]\n;;\nprint(scope(fn(s):\n  ws = map(0..20000, _ => worker(s))\n  each(ws, w => send(w[0], 1))\n  fold(ws, 0, (a, w) => a + await(w[1])!)\n;;)!)";
    let (out, took) = within(Duration::from_secs(3), || run(src));
    eprintln!("20,000 tasks {took:?}");
    assert_eq!(out, "20000\n");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

/// One program holds 2,000 HTTP connections at once (R4a): a server
/// whose handler waits on a channel, and 2,000 client tasks, connected
/// 100 at a time (below macOS's listen backlog of 128, past which the
/// kernel resets new connections). While all 2,000 handlers wait, the
/// process has only a few threads: no socket wait holds one. It starts
/// under `ulimit -Sn 256`, so it also needs fung's raised open file
/// limit (4,000 sockets). Then everything answers within 10 s.
#[test]
fn two_thousand_connections_at_once() {
    let _serial = serial();
    let limit = Duration::from_secs(10);
    let once = || {
        let child = Command::new("sh")
            .arg("-c")
            .arg("ulimit -Sn 256 && exec \"$0\" -e \"$1\" 20")
            .arg(fung_bin())
            .arg(CONNS)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut child = Reaped::new(child);
        let start = Instant::now();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n", "{:?}", child.stderr.take());
        let threads = threads_of(child.id());
        eprintln!(
            "2,000 connections: ready after {:?}, {threads} threads",
            start.elapsed()
        );
        assert!(threads < 100, "{threads} threads");
        child.stdin.take().unwrap().write_all(b"\n").unwrap();
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut out, &mut rest).unwrap();
        assert_eq!(rest, "2000\n");
        start.elapsed()
    };
    let took = tried(once, |took| *took < limit);
    assert!(took < limit, "{took:?}");
}

/// `fs.read` of a FIFO keeps up with a writer that streams 4 MB in
/// pieces larger than the FIFO's buffer (`head | cat`): within 1 s.
/// macOS reports no readiness for a piece after the first of one large
/// write, so a read that waited only for the event looked again only
/// every 50 ms (`pipe::RELOOK`): about 12 s for 4 MB before. The writer
/// starts after fung: its open waits until fung's read end is there.
#[test]
fn a_fifo_read_keeps_up_with_a_streaming_writer() {
    let _serial = serial();
    let limit = Duration::from_secs(1);
    let once = || {
        let dir = std::env::temp_dir().join(format!("fung-perf-fifo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let fifo = dir.join("pipe");
        let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(made.success());
        let start = Instant::now();
        let reader = Command::new(fung_bin())
            .args(["-e", "import fs\nprint(byte_len(fs.read(args[0])!))"])
            .arg(&fifo)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = Reaped::new(reader);
        let writer = Command::new("sh")
            .arg("-c")
            .arg("head -c 4000000 /dev/zero | cat > \"$0\"")
            .arg(&fifo)
            .spawn()
            .unwrap();
        let mut writer = Reaped::new(writer);
        let (out, killed) = reader.output_within(Duration::from_secs(30)).unwrap();
        let took = start.elapsed();
        assert!(writer.wait().unwrap().success());
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("4 MB through a FIFO {took:?}");
        assert!(!killed, "{took:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "4000000\n",
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        took
    };
    let took = tried(once, |took| *took < limit);
    assert!(took < limit, "{took:?}");
}

/// The threads of process `pid` now.
fn threads_of(pid: u32) -> usize {
    if cfg!(target_os = "linux") {
        return std::fs::read_dir(format!("/proc/{pid}/task"))
            .unwrap()
            .count();
    }
    let ps = Command::new("ps")
        .args(["-M", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&ps.stdout).lines().count() - 1
}

/// The program of `two_thousand_connections_at_once`: its argument is
/// the number of batches of 100 clients.
const CONNS: &str = "import http\nfn wait_for(cond) = cond() then nil else fn(): sleep(1ms); wait_for(cond) ;;()\nbatches = parse_int(args[0])!\n_n = batches * 100\n(go_tx, go_rx) = channel()\ncount = atom(0)\nh = fn(_req):\n  swap(count, c => c + 1)\n  _ = recv(go_rx)\n  \"ok\"\n;;\nfn ok(r) = match r:\n  Ok(_) => 1\n  _ => 0\n;;\nsupervise(fn(sc):\n  (port_tx, port) = channel(1)\n  s = spawn(sc, () => http.serve(\"127.0.0.1:0\", h, ready: a => send(port_tx, a)))\n  addr = recv(port)!\n  got = scope(fn(cs):\n    # in batches below the listen backlog (128 on macOS)\n    fn batch(_b) = map(0..100, _ => spawn(cs, () => http.get(\"http://\" + addr + \"/\")))\n    ts = flatten(map(0..batches, fn(b):\n      t = batch(b)\n      wait_for(() => deref(count) == (b + 1) * 100)\n      t\n    ;;))\n    print(\"ready\")\n    read_line()\n    close(go_tx)\n    fold(ts, 0, (a, t) => a + ok(await(t)!))\n  ;;)!\n  print(got)\n  cancel(s)\n;;, _e => nil)";

/// Fifty tasks wait on commands at once (R4b): no thread waits for one,
/// so the process has only a few threads (each command had four before:
/// a waiter, two output readers, an input feeder).
#[test]
fn fifty_commands_at_once() {
    let _serial = serial();
    let dir = std::env::temp_dir().join(format!("fung-fifty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = format!(
        "import fs\nfn wait_for(cond) = cond() then nil else fn(): sleep(5ms); wait_for(cond) ;;()\nd = \"{}\"\nprint(timeout(() => scope(fn(s):\n  ts = map(0..50, _i => spawn(s, () => sh(`touch {}/$$; sleep 1`)!.code))\n  wait_for(() => len(fs.list(d)!) == 50)\n  print(\"ready\")\n  read_line()\n  fold(ts, 0, (a, t) => a + await(t)!)\n;;)!, 20s)!)",
        dir.display(),
        dir.display()
    );
    let child = Command::new(fung_bin())
        .args(["-e", &src])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = Reaped::new(child);
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line, "ready\n", "{:?}", child.stderr.take());
    let threads = threads_of(child.id());
    eprintln!("50 commands: {threads} threads");
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut out, &mut rest).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rest, "0\n");
    assert!(threads < 20, "{threads} threads");
}

/// 50,000 tasks wait to receive on one channel, then get a value each:
/// a wait that ends leaves the channel's queue at no cost (R4b review: a
/// scan per wait made this quadratic).
#[test]
fn many_receivers_on_one_channel() {
    let _serial = serial();
    let src = "(tx, rx) = channel()\nprint(scope(fn(s):\n  ts = map(0..50000, _ => spawn(s, () => recv(rx)!))\n  each(0..50000, _i => send(tx, 1))\n  fold(ts, 0, (a, t) => a + await(t)!)\n;;)!)";
    let (out, took) = within(Duration::from_secs(1), || run(src));
    eprintln!("50,000 receivers on one channel {took:?}");
    assert_eq!(out, "50000\n");
    assert!(took < Duration::from_secs(1), "{took:?}");
}

/// 50,000 tasks await one task under a 1 ms deadline, then 50,000 more
/// await it until it ends: an `await` cut short leaves the task's
/// waiting list, and joining the list costs O(1) (review C3: the cut
/// waits stayed listed and every await scanned the list). Measured on an
/// Apple M2 Max release build: 2.1 s before, 0.22 s after. Within 1.5 s.
#[test]
fn many_awaits_on_one_task() {
    let _serial = serial();
    let src = "(go_tx, go) = channel()\nprint(scope(fn(s):\n  t = spawn(s, () => recv(go))\n  scope(c => each(0..50000, _ => spawn(c, fn(): _ = timeout(() => await(t), 1ms); nil ;;)))\n  ws = map(0..50000, _ => spawn(s, () => await(t)))\n  close(go_tx)\n  fold(ws, 0, (a, w) => a + (is_err(await(w)!!) then 1 else 0))\n;;)!)";
    let (out, took) = within(Duration::from_millis(1500), || run(src));
    eprintln!("100,000 awaits on one task {took:?}");
    assert_eq!(out, "50000\n");
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

/// Counts the tasks that reached their wait (`ready`), so the entry
/// cancels only once all of them wait.
const UNTIL_ALL: &str = "fn wait_for(cond) = cond() then nil else fn(): sleep(1ms); wait_for(cond) ;;()\nready = atom(0)\n";

/// 80,000 tasks wait to receive on one channel and are all cancelled:
/// each wait that ends leaves the queue at O(1) (review C4: a scan of
/// both queues per wait). 3.6 s before, 0.25 s after. Within 1.5 s.
#[test]
fn many_cancelled_receivers_on_one_channel() {
    let _serial = serial();
    let src = format!(
        "{UNTIL_ALL}(_tx, rx) = channel()\nprint(scope(fn(s):\n  each(0..80000, _ => spawn(s, fn(): swap(ready, n => n + 1); recv(rx) ;;))\n  wait_for(() => deref(ready) == 80000)\n  cancel(s)\n;;))"
    );
    let (out, took) = within(Duration::from_millis(1500), || run(&src));
    eprintln!("80,000 cancelled receivers {took:?}");
    assert_eq!(out, "Err({kind: 'cancelled, message: \"cancelled\"})\n");
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

/// 80,000 tasks are cancelled while in `with`'s `use`, and each `release`
/// parks: a release that ends drops its shield at O(1) (review C5: a
/// scan of every running release's shield). 2.2 s before, 0.43 s after
/// (80,000 timers). Within 1.5 s.
#[test]
fn many_releases_that_park() {
    let _serial = serial();
    let src = format!(
        "{UNTIL_ALL}print(scope(fn(s):\n  each(0..80000, i => spawn(s, () => with(() => i, fn(_r): swap(ready, n => n + 1); sleep(10s) ;;, _r => sleep(1ms))))\n  wait_for(() => deref(ready) == 80000)\n  cancel(s)\n;;))"
    );
    let (out, took) = within(Duration::from_millis(1500), || run(&src));
    eprintln!("80,000 releases that park {took:?}");
    assert_eq!(out, "Err({kind: 'cancelled, message: \"cancelled\"})\n");
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

/// Spec 10.4's latency, recorded only: a light request beside one whose
/// handler parses a big JSON text (about 6 MB). The heavy request reaches
/// its handler first and the parse starts once the light one is on its
/// way, so the light one's time includes what the parse holds of the run
/// thread. Printed for the R7 note; the bound is loose. The run is
/// bounded inside (`timeout`) and out (killed after 30 s).
#[test]
fn a_light_request_beside_a_heavy_parse() {
    let _serial = serial();
    for mode in ["light", "heavy"] {
        let once = || {
            let child = Command::new(fung_bin())
                .args(["-e", LATENCY, mode])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let (out, late) = Reaped::new(child)
                .output_within(Duration::from_secs(30))
                .unwrap();
            assert!(!late, "{mode}: still running after 30 s");
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(
                out.status.success(),
                "{text}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            eprintln!("latency ({mode}): {}", text.trim().replace('\n', ", "));
            text.lines()
                .find(|l| l.starts_with("light "))
                .unwrap_or_else(|| panic!("{mode}: {text}"))
                .to_string()
        };
        let light = tried(once, |light| light.ends_with(" true"));
        assert!(light.ends_with(" true"), "{mode}: {light}");
    }
}

/// A long native gives its turn about every millisecond (L6): beside a
/// big `json.parse`, `json.stringify`, `sort`, `unique` or `split`, a task
/// that ticks every millisecond is never kept waiting long (before L6:
/// 78 ms beside a 6 MB parse, the whole native). The longest wait is
/// held against the time the native itself took in the same run, not
/// against a fixed number of milliseconds: a native that holds the run
/// thread keeps the ticker waiting for all of its time, one that gives
/// its turn for a small part of it (here 2 to 4 ms of 30 to 180), and a
/// slow or busy machine stretches both (a fixed 10 ms failed on a CI
/// runner that took 11.3 ms beside `unique`, while the shortest native
/// here took 9 ms in all, so a held run thread would have passed). A
/// busy machine can still stall one run, so a run over the bound is
/// measured again (`tried`): a native that holds the run thread does in
/// all three.
#[test]
fn long_natives_give_their_turn() {
    let _serial = serial();
    for (what, work) in LONG_WORK {
        let src = format!(
            "{LONG_SETUP}{GAP}work = () => {work}\n(gap_ms, work_ms) = gap(work)\nprint(gap_ms, work_ms)"
        );
        let once = || {
            let (out, _) = run_file("gap", &src);
            let ms: Vec<f64> = out
                .split_whitespace()
                .map(|n| n.parse().unwrap_or_else(|_| panic!("{what}: {out}")))
                .collect();
            assert_eq!(ms.len(), 2, "{what}: {out}");
            (ms[0] / ms[1], ms[0], ms[1])
        };
        let (part, waited, took) = tried(once, |m| m.0 < 0.5);
        eprintln!("worst gap beside {what}: {waited} ms of {took} ms");
        assert!(
            part < 0.5,
            "{what}: a 1 ms ticker waited {waited} ms beside a native that took {took} ms"
        );
    }
}

/// A deadline cuts a long native short (L6): before, `timeout(…, 5ms)`
/// around a big `json.parse` or `sort` gave its value 75 ms late.
#[test]
fn deadlines_cut_long_natives() {
    let _serial = serial();
    for (what, work) in LONG_WORK {
        let src = format!(
            "{LONG_SETUP}t0 = time.monotonic()\nr = timeout(() => {work}, 5ms)\ntook = time.monotonic() - t0\nprint(match r:\n  Err({{kind: 'timeout, ...}}) => \"timeout\"\n  _ => \"value\"\n;;, took < 30ms)"
        );
        let (out, _) = tried(
            || run_file("deadline", &src),
            |(out, _)| out == "timeout true\n",
        );
        assert_eq!(out, "timeout true\n", "{what}");
    }
}

/// Inputs that take about 50 to 300 ms each in one go (release build).
const LONG_SETUP: &str = "import json\nimport time\n_rows = map(0..300000, i => {a: i, b: \"xxxxxxxx\"})\n_big = json.stringify(_rows)\n_xs = map(0..750000, i => (i * 7919) % 1000003)\n_text = repeat(\"word \", 4000000)\n";

const LONG_WORK: &[(&str, &str)] = &[
    ("json.parse", "len(json.parse(_big)!)"),
    ("json.stringify", "len(json.stringify(_rows))"),
    ("sort", "len(sort(_xs))"),
    ("sort_by", "len(sort_by(_xs, x => x))"),
    ("unique", "len(unique(_xs))"),
    ("split", "len(split(_text, \" \"))"),
    ("join", "len(join(_xs, \",\"))"),
    ("replace", "len(replace(_text, \"o\", \"00\"))"),
];

/// `gap(work)`: runs `work` beside a task that sleeps 1 ms at a time and
/// gives the longest wait between its wake-ups and the time `work` took,
/// in milliseconds. The ticker has started before the work does (a
/// state, not a sleep).
const GAP: &str = "fn gap(job) = scope(fn(s):\n  (started_tx, started) = channel(1)\n  (done_tx, done) = channel(1)\n  fn tick(prev, worst, start):\n    if start: send(started_tx, true) ;;\n    sleep(1ms)\n    now = time.monotonic()\n    worst2 = max([worst, now - prev])\n    match recv_now(done):\n      Ok(_) => worst2\n      _ => tick(now, worst2, false)\n    ;;\n  ;;\n  w = spawn(s, () => tick(time.monotonic(), 0ms, true))\n  recv(started)!\n  t0 = time.monotonic()\n  job()\n  took = time.monotonic() - t0\n  send(done_tx, true)\n  (ms(await(w)!), ms(took))\n;;)!\nfn ms(d) = d / 1ms\n";

const LATENCY: &str = "import http\nimport json\nimport time\nbig = json.stringify(map(0..100000, i => {id: i, name: \"item\", tags: [\"a\", \"b\"]}))\n(go_tx, go) = channel(1)\n(in_tx, arrived) = channel(1)\nh = fn(req):\n  if req.path == \"/heavy\":\n    send(in_tx, true)\n    recv(go)\n    _ = len(json.parse(big)!)\n    \"heavy\"\n  else:\n    \"ok\"\n  ;;\n;;\nprint(timeout(() => supervise(fn(sc):\n  (port_tx, port) = channel(1)\n  s = spawn(sc, () => http.serve(\"127.0.0.1:0\", h, ready: a => send(port_tx, a)))\n  addr = recv(port)!\n  heavy = args[0] == \"heavy\"\n  hv = heavy then spawn(sc, fn():\n    t0 = time.now()\n    http.get(\"http://\" + addr + \"/heavy\")!\n    time.now() - t0\n  ;;) else nil\n  if heavy: recv(arrived) ;;\n  t0 = time.now()\n  if heavy: send(go_tx, true) ;;\n  http.get(\"http://\" + addr + \"/light\")!\n  took = time.now() - t0\n  print(\"light\", took, took < 30ms)\n  if heavy: print(\"heavy\", await(hv)!) ;;\n  cancel(s)\n;;, _e => nil), 20s))\n";

/// VA46: text built up by interpolation grows in place like `acc + s`:
/// the first part is the accumulator, handed over by its last read.
#[test]
fn interpolation_builds_text_in_linear_time() {
    let _serial = serial();
    let src = "s = fold(0..200000, \"\", (acc, i) => \"${acc}line ${i};\")\nprint(len(s))";
    run(src);
    let (out, took) = within(LIMIT, || run(src));
    assert_eq!(out, "2288890\n");
    assert!(took < LIMIT, "{took:?}");
}

/// A way to build text up in a loop: its name, the text it starts from,
/// and the step, with `T` for the text so far and `P` for the piece.
const SHAPES: &[(&str, &str, &str)] = &[
    ("add", "\"\"", "T + P"),
    ("two pieces", "\"\"", "T + P + \"\\n\""),
    ("interpolation", "\"\"", "\"${T}${P}\\n\""),
    ("len", "\"\"", "capped(T + P)"),
    ("byte_len", "\"\"", "sized(T + P)"),
    ("empty", "\"\"", "T == \"\" then P else T + P"),
    ("joined piece", "\"\"", "T + join([P, \"x\"], \",\")"),
    ("trim", "\"\"", "trim_right(T) + \"\\n\\n\" + P + \"\\n\""),
    // what the text is read or cut for at each step, then added to
    ("comma", "\"[\"", "trim_right(T, \",\") + P + \",\""),
    ("slice", "\"x\"", "T[..len(T) - 1] + P + \",\""),
    (
        "read first",
        "\"x\"",
        "T + nothing(ends_with(T, \"\\n\")) + P",
    ),
    ("first char", "\"x\"", "T + nothing(T[0]) + P"),
    ("last char", "\"x\"", "T + nothing(T[len(T) - 1]) + P"),
];

/// The shapes that only add: the first of `SHAPES`, and the tail loop.
const ADDING: usize = 8;

/// What the pieces are: ASCII, text that is not, bytes that are not
/// UTF-8, and characters that arrive in two pieces (text read a block at
/// a time). Each piece is made anew, so nothing is known of it but what
/// making it tells.
const KINDS: &[(&str, &str)] = &[
    ("ascii", "fn p(i) = \"GET /index ${i} \""),
    ("korean", "fn p(i) = \"\u{c694}\u{ccad} ${i} \""),
    ("latin1", "fn p(i) = \"caf\\xe9 ${i} \""),
    (
        "halves",
        "fn p(i) = i % 2 == 0 then \"\u{ac00}${i}\\xed\\x95\" else \"\\x9c${i} \"",
    ),
];

/// The program that times `shapes` of text built from pieces of `kind`,
/// `n` steps each: held by one variable, or kept in a map that the step
/// makes anew (`held`). It prints a line `name: milliseconds bytes` for
/// each.
fn text_grid(kind: &str, held: bool, shapes: usize, n: usize) -> String {
    let mut src = String::from(
        "import time\n\
         fn capped(t) = len(t) > 2_000_000_000 then fail(\"long\") else t\n\
         fn sized(t) = byte_len(t) > 2_000_000_000 then fail(\"long\") else t\n\
         fn nothing(_x) = \"\"\n\
         fn timed(name, f):\n  t0 = time.monotonic()\n  r = f()\n  \
         print(\"${name}: ${(time.monotonic() - t0) // 1ms} ${byte_len(r)}\")\n;;\n",
    );
    src.push_str(kind);
    src.push('\n');
    for (name, init, step) in &SHAPES[..shapes.min(SHAPES.len())] {
        let step = step.replace('P', "p(i)");
        if held {
            let step = step.replace('T', "st.text");
            src.push_str(&format!(
                "timed(\"{name}\", () => fold(0..{n}, {{text: {init}, n: 0}}, \
                 (st, i) => {{text: {step}, n: st.n + 1}}).text)\n"
            ));
        } else {
            let step = step.replace('T', "acc");
            src.push_str(&format!(
                "timed(\"{name}\", () => fold(0..{n}, {init}, (acc, i) => {step}))\n"
            ));
        }
    }
    if held {
        src.push_str(&format!(
            "fn go(i, st) = i == {n} then st else go(i + 1, {{text: st.text + p(i), n: st.n}})\n\
             timed(\"tail loop\", () => go(0, {{text: \"\", n: 0}}).text)\n"
        ));
    } else {
        src.push_str(&format!(
            "fn go(i, acc) = i == {n} then acc else go(i + 1, acc + p(i))\n\
             timed(\"tail loop\", () => go(0, \"\"))\n"
        ));
    }
    src
}

/// The cost of building text up does not depend on what the text is
/// (D195, guideline 4): every way of adding to the end of a text, of
/// reading it and of cutting its end at each step, over every kind of
/// piece and both ways of holding the text, takes time in proportion to
/// what is added. The value layer remembers things about a string so
/// that this holds (its characters, whether it is ASCII and UTF-8, a
/// buffer with room, the text a piece was cut from, a shared tail), and
/// an operation that does not hand one of them on makes one cell of this
/// grid quadratic: such cells were found one or a few at a time in nine
/// reviews running.
///
/// 80,000 steps a cell. Measured on an Apple M-series release build: 20
/// to 90 ms a cell, and 0.6 s or more for a cell that copies or reads
/// the whole text at each step.
///
/// Not in the grid, and named in the manual (`for.md`): adding to the
/// front, adding to a piece that does not start its text, two texts
/// grown from one. A text that ends in the middle of a character is only
/// added to here: read or cut at each step it is copied each time.
#[test]
fn building_text_up_stays_linear_whatever_the_text_is() {
    let _serial = serial();
    const STEPS: usize = 80_000;
    let mut slow = Vec::new();
    let mut cells = 0;
    for held in [false, true] {
        for (kind, piece) in KINDS {
            let shapes = if *kind == "halves" {
                ADDING
            } else {
                SHAPES.len()
            };
            let src = text_grid(piece, held, shapes, STEPS);
            let times = |out: &str| -> Vec<(String, u128)> {
                out.lines()
                    .map(|line| {
                        let (name, rest) = line.split_once(": ").expect("name: ms bytes");
                        let ms = rest.split(' ').next().expect("ms");
                        (name.to_string(), ms.parse().expect("milliseconds"))
                    })
                    .collect()
            };
            let over = |out: &String| -> Vec<(String, u128)> {
                let limit = LIMIT.as_millis();
                times(out).into_iter().filter(|c| c.1 >= limit).collect()
            };
            let out = tried(|| run_file("text", &src).0, |out| over(out).is_empty());
            let held = if held { "held" } else { "alone" };
            let row = times(&out);
            assert_eq!(row.len(), shapes + 1, "{held} {kind}: {out}");
            cells += row.len();
            eprintln!(
                "{held:<5} {kind:<7} {}",
                row.iter()
                    .map(|(name, ms)| format!("{name} {ms}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            for (name, ms) in over(&out) {
                slow.push(format!("{held} {kind}, {name}: {ms} ms"));
            }
        }
    }
    assert_eq!(cells, 6 * 14 + 2 * 9);
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}
