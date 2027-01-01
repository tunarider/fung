//! The M4 instructions: collections, indexing, slices, `in`, `!` `?` `~` `~!`,
//! partial application, and their runtime errors.

use crate::testutil::{Opts, exec, run};

/// Runs every case and reports all mismatches at once.
pub(super) fn check_out(cases: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (src, want) in cases {
        let o = exec(src, Opts::default());
        if !o.code.is_empty() || o.out != *want {
            bad.push(format!(
                "{src:?}: out={:?} code={} err={:?}, want {want:?}",
                o.out, o.code, o.err
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Runs every case and checks the error code it stops with.
pub(super) fn check_code(cases: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (src, want) in cases {
        let o = exec(src, Opts::default());
        if o.code != *want {
            bad.push(format!(
                "{src:?}: code={} err={:?}, want {want}",
                o.code, o.err
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The headline of the error a program stops with.
pub(super) fn headline(src: &str) -> String {
    exec(src, Opts::default())
        .error
        .map(|e| e.headline)
        .unwrap_or_default()
}

/// The headline of the first error a program gives, before it runs or
/// while it runs.
pub(super) fn first_error(src: &str) -> String {
    let o = exec(src, Opts::default());
    match o.error {
        Some(e) => e.headline,
        None => o.err.lines().next().unwrap_or("").to_string(),
    }
}

#[test]
fn collections_run() {
    check_out(&[
        (
            "print([1, \"a\", [2]], (1,), (), {name: \"x\", \"a b\": 1}, Circle(3), 0..3, 0..=3)",
            "[1, \"a\", [2]] (1,) () {name: \"x\", \"a b\": 1} Circle(3) 0..3 0..=3\n",
        ),
        (
            "xs = [10, 20, 30]\nprint(xs[0], xs[2], xs[1..3], xs[..1], xs[1..], xs[0..0], xs[3..])",
            "10 30 [20, 30] [10] [20, 30] [] []\n",
        ),
        (
            "print(\"참치회\"[1], \"참치회\"[1..], len(\"참치\"), len([1, 2]), len(0..10))",
            "치 치회 2 2 10\n",
        ),
        (
            "m = {name: \"x\", port: 80}\nprint(m.name, m[\"port\"], len(m))",
            "x 80 2\n",
        ),
        (
            "print(1 in [1, 2], 3 in [1, 2], \"ell\" in \"hello\", \"k\" in {k: 1}, 5 in 0..10, 10 in 0..10, 10 in 0..=10, 2 not in [1])",
            "true false true true true false true true\n",
        ),
        (
            "print([1] + [2], [1, 2] == [1, 2], [1] == [2], {a: 1, b: 2} == {b: 2, a: 1}, [1, 2] < [1, 3], Ok(1) == Ok(1))",
            "[1, 2] true false true true true\n",
        ),
        (
            "print(type_of(Circle(3)), type_of(Red), type_of([]), type_of(0..1))",
            "Circle 'sym 'list 'range\n",
        ),
        (
            "fn area(_s: Circle | Rect) = 1\nprint(area(Circle(3)))",
            "1\n",
        ),
        (
            "xs = [1, 2, 3]\nprint(xs |> len, xs |> map(x => x * 2), xs |> map(x => x + 1) |> len)",
            "3 [2, 4, 6] 3\n",
        ),
        (
            "for x in [1, 2]: print(x * 10) ;;\nfor i in 0..2: print(i) ;;",
            "10\n20\n0\n1\n",
        ),
        ("for (k, v) in [(1, 2), (3, 4)]: print(k + v) ;;", "3\n7\n"),
        (
            "fn count(...xs) = len(xs)\nprint(count(), count(1, 2, 3))",
            "0 3\n",
        ),
        (
            "fn f(_a, ...rest) = rest\nprint(f(1), f(1, 2, 3))",
            "[] [2, 3]\n",
        ),
        (
            "add = (a, b) => a + b\ninc = add(1, _)\nprint(inc(5), inc(10))",
            "6 11\n",
        ),
        (
            "fn join3(a, b, c) = a + b + c\nmid = join3(\"<\", _, \">\")\nprint(mid(\"x\"))",
            "<x>\n",
        ),
    ]);
}

/// An uppercase name in a type annotation is a tag name, whatever it
/// spells (D134): `Int` is the tag `Int`, not the type `int`.
#[test]
fn uppercase_annotations_are_tag_names() {
    check_out(&[
        (
            "type token = Int | Str\nfn show(t: token) = t\nprint(show(Int(3)), show(Str(\"a\")))",
            "Int(3) Str(\"a\")\n",
        ),
        (
            "fn show(t: Int | Str) -> Int | Str = t\nprint(show(Int(3)), show(Str(\"a\")))",
            "Int(3) Str(\"a\")\n",
        ),
        // Like any tag name, the bare symbol of that name too.
        (
            "fn f(x: List | Bool) = x\nprint(f(List), f(Bool(1)))",
            "List Bool(1)\n",
        ),
    ]);
    check_code(&[
        ("fn f(x: Int) = x\nf(3)", "E0403"),
        ("fn f(x) -> String = x\nf(\"a\")", "E0404"),
        ("fn f(a: integer) = a", "E0212"),
    ]);
}

#[test]
fn review_fixes() {
    check_out(&[
        (
            "xs = [1, 2, 3]\nprint(xs[1..=2], xs[0..=2], xs[..=0], \"참치회\"[1..=1])",
            "[2, 3] [1, 2, 3] [1] 치\n",
        ),
        (
            "xs = [1, 2, 3]\ni = nil\nprint(xs[i ~ 0], xs[true then 1 else 2])",
            "1 2\n",
        ),
        ("a = 1\nfor (p, q) in [(2, 3)]: print(p + q, a) ;;", "5 1\n"),
    ]);
    check_code(&[
        ("[1, 2, 3][1..=3]", "E0507"),
        ("Err()!", "E0117"),
        // A result holds exactly one value (SP12): Err(1, 2) is not a value.
        ("Err(1, 2)!", "E0236"),
    ]);
}

#[test]
fn partial_evaluates_fixed_args_once() {
    let (out, _, code) = run(
        "fn f(a, b) = a + b\nfn side(): print(\"once\"); 0 ;;\ng = f(side(), _)\n_ = g(1)\n_ = g(2)",
    );
    assert_eq!((out.as_str(), code), ("once\n", 0));
}

/// A bare `Ok` or `Err` is its symbol, like any bare tag (D123): no
/// result, and the printed form reads back.
#[test]
fn bare_result_tags_are_symbols() {
    check_out(&[
        (
            "x = Ok\nprint(x, [Err], x == sym(\"Ok\"), type_of(x), type_of(Ok(1)) == Ok)",
            "Ok [Err] true 'sym true\n",
        ),
        (
            "fn f(r) = match r:\n  Ok => \"sym\"\n  Ok(v) => \"ok ${v}\"\n  _ => \"?\"\n;;\nprint(f(Ok), f(Ok(1)), f(Err))",
            "sym ok 1 ?\n",
        ),
        (
            "fn f(x) -> Ok | Err = x\nprint(f(Ok), f(Err), f(Ok(1)))",
            "Ok Err Ok(1)\n",
        ),
        (
            "r = sym(\"Ok\")\nprint(\"${r}\", r ~ 1, is_ok(r), is_err(Err))",
            "Ok Ok false false\n",
        ),
        ("x = 1 |> Ok()\nprint(x)", "Ok(1)\n"),
    ]);
    check_code(&[
        ("fn f() = Ok\nf()!", "E0605"),
        ("fn f(r) = r?\nf(Err)", "E0605"),
        ("print(Ok(1, 2))", "E0236"),
        ("x = 1 |> Ok(2)", "E0236"),
        ("print(Ok())", "E0117"),
        ("x = 1 |> (Ok)", "E0401"),
        ("print('Ok)", "E0128"),
        ("print(Ok ~! 1)", "E0605"),
    ]);
}

#[test]
fn result_operators() {
    check_out(&[
        (
            "five = len(\"abcde\")\nprint(Ok(1)!, Ok(2) ~! 0, nil ~ 3, Err(\"e\") ~! 4, five ~ 6)",
            "1 2 3 4 5\n",
        ),
        // `~` looks only for nil: a result stays as it is (D184)
        (
            "r = Ok(2)\ne = Err(\"e\")\nw = Ok(nil)\nprint(r ~ 0, e ~ 4, w ~ 5, false ~ 6)",
            "Ok(2) Err(\"e\") Ok(nil) false\n",
        ),
        // `~!` gives an `Ok`'s payload, a nil one too
        ("w = Ok(nil)\nprint(w ~! 5)", "nil\n"),
        // the right side runs only when it is needed
        (
            "fn boom() = fail(\"no\")\nn = 1\nprint(n ~ boom(), Ok(2) ~! boom())",
            "1 2\n",
        ),
        // one level, from the left (D186)
        ("w = Ok(nil)\nprint(w ~! 1 ~ 2)", "2\n"),
        ("e = Err(0)\nprint(e ~! nil ~ 2)", "2\n"),
        (
            "m = {}\nprint(get(m, \"p\") ~ parse_int(\"7\") ~! 0)",
            "7\n",
        ),
        // a postfix operator before a default, spaced or not (D185)
        ("w = Ok(nil)\nprint(w!~5, w! ~ 5)", "5 5\n"),
        (
            "fn f(r) = Ok(r?~!5)\nprint(f(Ok(Err(1))), f(Err(2)))",
            "Ok(5) Err(2)\n",
        ),
        // two `?` unwrap two layers, as two `!` do
        (
            "fn f(r) = Ok(r?? + 1)\nprint(f(Ok(Ok(1))), f(Ok(Err('in))), f(Err('out)))",
            "Ok(2) Err('in) Err('out)\n",
        ),
        (
            "fn f(r) = r? + 1\nprint(f(Ok(1)), f(Err(\"bad\")))",
            "2 Err(\"bad\")\n",
        ),
        (
            "fn f(r) -> Ok | Err = Ok(r? * 2)\nprint(f(Ok(2)), f(Err('x)))",
            "Ok(4) Err('x)\n",
        ),
        ("print(nil ~ Err(1) ~! 2)", "2\n"),
    ]);
    check_code(&[
        ("Err({kind: 'x, message: \"boom\"})!", "E0603"),
        // nil is no result either: one rule, one code (D197)
        ("nil!", "E0605"),
        // `?` takes only a result, as `!` does (SP13).
        ("fn f(r) = r?\nf(nil)", "E0605"),
        ("5!", "E0605"),
        ("fn f(r) = r?\nf(1)", "E0605"),
        // `~!` takes only a result, as `!` and `?` do (D184)
        ("fn f(r) = r ~! 0\nprint(f(nil))", "E0605"),
        ("fn f(r) = r ~! 0\nprint(f(1))", "E0605"),
        ("fn f(r) = r ~! 0\nprint(f(\"a\"))", "E0605"),
    ]);
    assert_eq!(
        headline("fn f(r) = r ~! 0\nprint(f(nil))"),
        "error[E0605]: `~!` on a value of type nil, which is not a result (Ok(x) or Err(e))"
    );
    // nil under one of the three operators: the help names `~`, nil's
    // default. A function that takes results (`try_map`) has no such
    // help: its `f` is to give a result, not a default.
    const NIL_HELP: &str = "help: nil is not a failure; give it a default with `~`";
    for (src, helped) in [
        ("fn f(r) = r!\nprint(f(nil))", true),
        ("fn f(r) = r?\nprint(f(nil))", true),
        ("fn f(r) = r ~! 0\nprint(f(nil))", true),
        ("print(nil!)", true),
        ("fn f(r) = r!\nprint(f(1))", false),
        ("print(1!)", false),
        ("fn g(_x) = nil\nprint(try_map([1], g))", false),
    ] {
        let o = exec(src, Opts::default());
        assert_eq!(o.code, "E0605", "{src}");
        assert_eq!(o.err.contains(NIL_HELP), helped, "{src}: {}", o.err);
    }
    assert_eq!(
        headline("fn f(r) = r ~! 0\nprint(f(1))"),
        "error[E0605]: `~!` on a value of type int, which is not a result (Ok(x) or Err(e))"
    );
    assert_eq!(
        headline("Err({kind: 'x, message: \"boom\"})!"),
        "error[E0603]: unhandled Err: boom"
    );
}

#[test]
fn runtime_errors_m4() {
    check_code(&[
        ("[1][1]", "E0507"),
        ("[1][-2]", "E0507"),
        ("[1][-1]", "E0507"),
        ("\"ab\"[-1]", "E0507"),
        ("[1, 2][..-1]", "E0507"),
        ("\"ab\"[-1..]", "E0507"),
        ("[1, 2][0..3]", "E0507"),
        ("{a: 1}.b", "E0508"),
        ("{a: 1}[\"b\"]", "E0508"),
        ("(1, 2)[0]", "E0509"),
        ("5[0]", "E0509"),
        ("(1,)[0..1]", "E0511"),
        ("1 in 1", "E0512"),
        ("1 in \"a\"", "E0501"),
        ("[1][\"a\"]", "E0509"),
        ("\"a\"..\"b\"", "E0501"),
        ("match 1: 0 => 1 ;;", "E0601"),
        ("(_a, _b) = (1, 2, 3)", "E0602"),
        ("Ok(_x) = Err(1)", "E0602"),
        ("map(1, x => x)", "E0403"),
    ]);
}

/// Whole reports and headlines, as `fung` prints them.
#[test]
fn m4_error_reports() {
    let cases = [
        (
            "fn id(v) = v\n1 in id(\"a\")",
            "error[E0501]: cannot search str and int",
        ),
        (
            "Ok(_x) = Err(1)",
            "error[E0602]: value Err(1) does not match the pattern",
        ),
        (
            "fn id(v) = v\nid((1,))[0..1]",
            "error[E0511]: cannot slice a value of type tuple",
        ),
        (
            "fn id(v) = v\nid(nil)!",
            "error[E0605]: `!` on a value of type nil, which is not a result (Ok(x) or Err(e))",
        ),
        (
            "fn id(v) = v\nid(5)!",
            "error[E0605]: `!` on a value of type int, which is not a result (Ok(x) or Err(e))",
        ),
        (
            "fn f(r) = r?\nf(1)",
            "error[E0605]: `?` on a value of type int, which is not a result (Ok(x) or Err(e))",
        ),
        (
            "[1, 2, 3][1..=3]",
            "error[E0507]: slice end 3 is out of range (length 3)",
        ),
        (
            "fn id(v) = v\n1 in id((1, 2))",
            "error[E0512]: cannot test membership in a value of type tuple",
        ),
    ];
    for (src, want) in cases {
        assert_eq!(headline(src), want, "{src:?}");
    }
    let (_, err, code) = run("Err({kind: 1, message: \"boom\"})!");
    assert_eq!(
        err,
        "error[E0603]: unhandled Err: boom\n  --> -e:1:32\n  |\n1 | Err({kind: 1, message: \"boom\"})!\n  |                                ^\n  |\n call path (innermost first):\n   -e:1       <entry>\n"
    );
    assert_eq!(code, 1);
    // a literal's error is the compiler's (D166): the same report
    // without the call path
    let (_, err, _) = run("print((1,2).x)");
    assert_eq!(
        err,
        "error[E0509]: cannot index tuple with str\n  --> -e:1:12\n  |\n1 | print((1,2).x)\n  |            ^\n  |\n help: a tuple has no fields: only maps and modules do\n"
    );
    let (_, err, _) = run("p = (1, 2)\nprint(p.x)");
    assert_eq!(
        err,
        "error[E0509]: cannot index tuple with str\n  --> -e:2:8\n  |\n2 | print(p.x)\n  |        ^\n  |\n call path (innermost first):\n   -e:2       <entry>\n help: a tuple has no fields: only maps and modules do\n"
    );
}

/// A pattern or `!` error shows at most the first 200 characters of the
/// value, then `…`: a list of a million ints would print megabytes into
/// a one-line headline.
#[test]
fn errors_cut_long_values_in_the_headline() {
    let head = |src: &str| exec(src, Opts::default()).error.expect(src).headline;
    let ints: Vec<String> = (0..1000).map(|i| i.to_string()).collect();
    let list: String = format!("[{}", ints.join(", ")).chars().take(200).collect();
    assert_eq!(
        head("[_a] = map(0..1000000, x => x)"),
        format!("error[E0602]: value {list}… does not match the pattern")
    );
    assert_eq!(
        head("match map(0..1000000, x => x): [] => 0 ;;"),
        format!("error[E0601]: no pattern matched {list}…")
    );
    let xs = "x".repeat(300);
    assert_eq!(
        head(&format!("Err({{message: \"{xs}\"}})!")),
        format!("error[E0603]: unhandled Err: {}…", &xs[..200])
    );
    // 200 characters exactly are shown whole, quotes included.
    let fits = "가".repeat(198);
    assert_eq!(
        head(&format!("match \"{fits}\": \"\" => 0 ;;")),
        format!("error[E0601]: no pattern matched \"{fits}\"")
    );
    let over = "가".repeat(199);
    assert_eq!(
        head(&format!("match \"{over}\": \"\" => 0 ;;")),
        format!("error[E0601]: no pattern matched \"{}…", &over[..199 * 3])
    );
}

/// VA28: a value whose parts are shared shows its start at once, however
/// long its whole text would be; `assert`'s notes are cut the same way.
#[test]
fn errors_show_a_shared_value_at_once() {
    let x = "x = fold(0..40, [1], (a, _i) => [a, a])\n";
    let head = |src: &str| {
        exec(&format!("{x}{src}"), Opts::default())
            .error
            .expect(src)
            .headline
    };
    let start = format!("{}1]", "[".repeat(41));
    assert!(head("[_y] = x").starts_with(&format!("error[E0602]: value {start}")));
    assert!(head("[_y] = x").ends_with("… does not match the pattern"));
    assert!(head("match x: [] => 1 ;;").ends_with('…'));
    let o = exec(&format!("{x}assert x != x"), Opts::default());
    let e = o.error.expect("assert fails");
    assert!(e.headline.starts_with("error[E0807]"), "{}", e.headline);
    let notes = e.notes.join("\n");
    assert!(notes.contains(&format!("x = {start}")), "{notes}");
    assert!(notes.len() < 1000, "{notes}");
    // A conversion's message cuts the value too.
    assert!(head("int(x)").len() < 300);
}

/// A guard on alternatives is tried with each alternative in turn (03):
/// the arm is taken when any alternative matches and passes the guard,
/// nested alternatives included. Without a guard the first match wins,
/// as before.
#[test]
fn a_failed_guard_tries_the_next_alternative() {
    check_out(&[
        (
            "fn big(p) = match p: (a, _) | (_, a) when a > 1 => a; _ => -1 ;;\n\
             print(big((0, 5)), big((7, 0)), big((0, 0)), big((3, 9)))",
            "5 7 -1 3\n",
        ),
        (
            "fn f(r) = match r: Ok((a, _) | (_, a)) when a > 1 => a; _ => -1 ;;\n\
             print(f(Ok((0, 5))), f(Ok((0, 0))), f(Err(1)))",
            "5 -1 -1\n",
        ),
        (
            "fn f(x) = match x: (1, a) | (a, 1) when a == 2 => \"two\"; _ => \"no\" ;;\n\
             print(f((1, 2)), f((2, 1)), f((1, 1)))",
            "two two no\n",
        ),
        // the guard runs once per alternative tried
        (
            "fn g(a):\n  print(\"g\", a)\n  a > 1\n;;\n\
             print(match (0, 5): (a, _) | (_, a) when g(a) => a; _ => -1 ;;)",
            "g 0\ng 5\n5\n",
        ),
    ]);
    // only the `|` that bind names are spread, so the limit counts those
    // (D131): each nested one multiplies them
    let names = |n: usize| {
        (1..=n)
            .map(|i| format!("(a{i}, _) | (_, a{i})"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let sum = |n: usize| {
        (1..=n)
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    check_code(&[(
        &format!(
            "print(match 1: [{}] when {} > 0 => 1; _ => 2 ;;)",
            names(9),
            sum(9)
        ),
        "E0230",
    )]);
    let pairs = ["(1, 2)"; 8].join(", ");
    check_out(&[(
        &format!(
            "print(match [{pairs}]: [{}] when {} == 8 => 1; _ => 2 ;;)",
            names(8),
            sum(8)
        ),
        "1\n",
    )]);
    // a `|` that binds nothing is no multiplier: nine of them, or
    // two hundred, compile, and the guard still sees every way to match
    let many = ["1 | 2"; 9].join(", ");
    let plain = ["2"; 9].join(", ");
    let wide = ["1 | 2"; 200].join(", ");
    let wide_vals = vec!["2"; 200].join(", ");
    check_out(&[
        (
            &format!("print(match [{plain}]: [{many}] when true => 1; _ => 2 ;;)"),
            "1\n",
        ),
        (
            &format!("print(match [{wide_vals}]: [{wide}] when true => 1; _ => 2 ;;)"),
            "1\n",
        ),
        (
            &format!("print(match [{plain}, 7]: [{many}, a] when a == 7 => a; _ => 0 ;;)"),
            "7\n",
        ),
        // the names bind in the alternatives that do, around ones that do not
        (
            "fn f(p) = match p: (1 | 2, (a, _) | (_, a)) when a > 1 => a; _ => -1 ;;\n\
             print(f((2, (0, 5))), f((1, (7, 0))), f((3, (9, 9))), f((1, (0, 0))))",
            "5 7 -1 -1\n",
        ),
    ]);
}

/// FE55: a parameter with no name in the source (a hole, a pattern) is
/// called by its place, and a hole cannot be named.
#[test]
fn hidden_parameters_are_called_by_place() {
    assert_eq!(
        first_error("f = fn((_a, _b), _c): 1 ;;\nf()"),
        "error[E0407]: missing argument 1"
    );
    assert_eq!(
        first_error("fn s2(a, b) = a - b\ng = s2(_, 1)\ng()"),
        "error[E0407]: missing argument 1"
    );
    assert!(
        first_error("fn s2(a, b) = a - b\ng = s2(_, 1)\nprint(g(h0: 5))")
            .starts_with("error[E0406]")
    );
    assert_eq!(
        first_error("f = fn(a, b): [a, b] ;;\nf(1)"),
        "error[E0407]: missing argument `b`"
    );
}

/// An argument that is not of its parameter's type stops at the call,
/// as a builtin's does (VM61): the place is the call, also when that
/// call is a tail call whose frame the callee took over, and a note says
/// whose parameter it is. A default that is computed is checked where
/// the parameter stands, since no call wrote it.
#[test]
fn a_wrong_argument_points_at_the_call() {
    let src = "fn area(w: num, h: num) = w * h\nfn report(shape) = area(shape.w, shape.h)\nfn main():\n  print(report({w: 2, h: 3}))\n  print(report({w: 2, h: \"3\"}))\n  nil\n;;\nmain()";
    let o = exec(src, Opts::default());
    assert_eq!(o.out, "6\n");
    assert_eq!(
        o.err,
        "error[E0403]: argument `h` must be num, got str\n  --> -e:2:24\n  |\n2 | fn report(shape) = area(shape.w, shape.h)\n  |                        ^\n  |\n  note: `h` is a parameter of `area`, declared at -e:1\n call path (innermost first):\n   -e:2       report\n   -e:5       main\n   -e:8       <entry>\n help: read a number from text with `parse_int(s)!` or `parse_float(s)!`, or handle its Err\n"
    );
    // not a tail call, a named argument, a callback
    for (src, at, note) in [
        (
            "fn f(x: int) = x\ny = \"a\"\nprint(f(y) + 1)",
            "-e:3:8",
            "note: `x` is a parameter of `f`, declared at -e:1",
        ),
        (
            "fn f(a, b: str = \"x\") = \"${a}${b}\"\nn = 1\nprint(f(0, b: n))",
            "-e:3:8",
            "note: `b` is a parameter of `f`, declared at -e:1",
        ),
        (
            "fn double(x: int) = x * 2\nprint(map([1, \"a\"], double))",
            "-e:2:10",
            "note: `x` is a parameter of `double`, declared at -e:1",
        ),
        // a function without a name
        (
            "xs = [1, \"a\"]\nprint(map(xs, fn(x: int): x * 2 ;;))",
            "-e:2:10",
            "note: `x` is a parameter of the function, declared at -e:2",
        ),
    ] {
        let o = exec(src, Opts::default());
        assert_eq!(o.code, "E0403", "{src}");
        assert!(o.err.contains(&format!("--> {at}\n")), "{src}\n{}", o.err);
        assert!(o.err.contains(note), "{src}\n{}", o.err);
    }
    // a computed default: where the parameter stands, with the note
    // every such error has (D200)
    let o = exec(
        "fn one() = 1\nfn f(a, b: str = one()) = \"${a}${b}\"\nprint(f(0))",
        Opts::default(),
    );
    assert_eq!(o.code, "E0403");
    assert!(o.err.contains("--> -e:2:9\n"), "{}", o.err);
    assert!(
        o.err
            .contains("note: `b` is a parameter of `f`, declared at -e:2\n"),
        "{}",
        o.err
    );
    // given arguments are checked whether or not defaults are filled
    let o = exec(
        "fn f(a: int, b = 2) = a + b\nx = \"a\"\nprint(f(x))",
        Opts::default(),
    );
    assert!(o.err.contains("--> -e:3:8\n"), "{}", o.err);
}

/// An argument that does not match its parameter's pattern stops at the
/// call too (D190): E0602 stands where the value was given, also when
/// the call is a tail call, and a note says which parameter of which
/// function the pattern is. Parameters are checked in the order they
/// are declared, a type or a pattern alike.
#[test]
fn an_argument_that_misses_the_pattern_points_at_the_call() {
    let src = "fn area((w, h)) = w * h\nfn report(shape) = area(shape.size)\nfn main():\n  print(report({size: (2, 3)}))\n  print(report({size: [2, 3]}))\n  nil\n;;\nmain()";
    let o = exec(src, Opts::default());
    assert_eq!(o.out, "6\n");
    assert_eq!(
        o.err,
        "error[E0602]: value [2, 3] does not match the pattern\n  --> -e:2:24\n  |\n2 | fn report(shape) = area(shape.size)\n  |                        ^\n  |\n  note: the pattern is parameter 1 of `area`, declared at -e:1\n call path (innermost first):\n   -e:2       report\n   -e:5       main\n   -e:8       <entry>\n"
    );
    for (src, at, note) in [
        // not a tail call
        (
            "fn area((w, h)) = w * h\ns = [2, 3]\nprint(area(s) + 1)",
            "-e:3:11",
            "note: the pattern is parameter 1 of `area`, declared at -e:1",
        ),
        // the second parameter
        (
            "fn dist((x1, y1), (x2, y2)) = x2 - x1 + y2 - y1\np = [3, 4]\nprint(dist((0, 0), p))",
            "-e:3:11",
            "note: the pattern is parameter 2 of `dist`, declared at -e:1",
        ),
        // a callback, with and without a name
        (
            "fn area((w, h)) = w * h\nprint(map([(1, 2), [3, 4]], area))",
            "-e:2:10",
            "note: the pattern is parameter 1 of `area`, declared at -e:1",
        ),
        (
            "ps = [(1, 2), [3, 4]]\nprint(map(ps, ((a, b)) => a + b))",
            "-e:2:10",
            "note: the pattern is parameter 1 of the function, declared at -e:2",
        ),
        // a list, a map and a tag pattern
        (
            "fn head([x, ...]) = x\ne = []\nprint(head(e))",
            "-e:3:11",
            "note: the pattern is parameter 1 of `head`, declared at -e:1",
        ),
        (
            "fn label({name, ...}) = name\nm = {id: 1}\nprint(label(m))",
            "-e:3:12",
            "note: the pattern is parameter 1 of `label`, declared at -e:1",
        ),
        (
            "fn r(Circle(x)) = x\nv = Square(1)\nprint(r(v))",
            "-e:3:8",
            "note: the pattern is parameter 1 of `r`, declared at -e:1",
        ),
        // a default after the pattern reads its names: still the call
        (
            "fn f((w, h), scale = w) = w * h * scale\ns = [2, 3]\nprint(f(s))",
            "-e:3:8",
            "note: the pattern is parameter 1 of `f`, declared at -e:1",
        ),
    ] {
        let o = exec(src, Opts::default());
        assert_eq!(o.code, "E0602", "{src}\n{}", o.err);
        assert!(o.err.contains(&format!("--> {at}\n")), "{src}\n{}", o.err);
        assert!(o.err.contains(note), "{src}\n{}", o.err);
    }
    // in the order declared: the first wrong argument is the one reported
    for (src, code) in [
        (
            "fn f(a: int, (x, y)) = a + x + y\ns = \"s\"\np = [1]\nprint(f(s, p))",
            "E0403",
        ),
        (
            "fn f((x, y), a: int) = a + x + y\ns = \"s\"\np = [1]\nprint(f(p, s))",
            "E0602",
        ),
    ] {
        let o = exec(src, Opts::default());
        assert_eq!(o.code, code, "{src}\n{}", o.err);
        assert!(o.err.contains("--> -e:4:8\n"), "{src}\n{}", o.err);
    }
    // what matches is bound as before
    let o = exec(
        "fn f((w, h), [x, ...rest], {k, ...}, scale = w) = [w, h, x, rest, k, scale]\nprint(f((1, 2), [3, 4, 5], {k: 6, j: 7}))",
        Opts::default(),
    );
    assert_eq!(o.out, "[1, 2, 3, [4, 5], 6, 1]\n", "{}", o.err);
    // an assignment and a `for` stand where they are written
    let o = exec("s = [2, 3]\n(w, h) = s\nprint(w, h)", Opts::default());
    assert_eq!(o.code, "E0602");
    assert!(o.err.contains("--> -e:2:1\n"), "{}", o.err);
    assert!(!o.err.contains("note:"), "{}", o.err);
}
