//! The M6 instructions: assert, test blocks, dbg and parameter patterns
//! (the REPL's globals are tested in `repl_tests.rs`).

use super::m4_tests::{check_code, check_out};
use crate::testutil::{Opts, Setup, exec, on_big_stack, run, setup};
use crate::vm::Stop;

#[test]
fn assert_reports() {
    let cases: [(&str, &[&str]); 4] = [
        (
            "fn f(x) = x + 1\nassert f(1) == 3",
            &["assertion failed: f(1) == 3", "f(1) = 2"],
        ),
        (
            "a = 1\nb = 2\nassert a > b",
            &["assertion failed: a > b", "a = 1", "b = 2"],
        ),
        ("assert false", &["assertion failed: false"]),
        ("xs = []\nassert first(xs) == 1", &["first(xs) = nil"]),
    ];
    for (src, wants) in cases {
        let o = exec(src, Opts::default());
        let e = o.error.unwrap_or_else(|| panic!("{src:?}: no error"));
        assert_eq!(e.code, "E0807", "{src:?}");
        let text = e.headline.clone() + "\n" + &e.notes.join("\n");
        for w in wants {
            assert!(text.contains(w), "{src:?}: {text:?} lacks {w:?}");
        }
    }
    check_code(&[("assert 1", "E0505"), ("assert 1 < \"a\"", "E0501")]);
    check_out(&[(
        "fn f(): print(\"f\"); 1 ;;\nfn g(): print(\"g\"); 1 ;;\nassert f() == g()\nprint(\"ok\")",
        "f\ng\nok\n",
    )]);
    check_code(&[("assert 1 != 1.0", "E0807")]);
}

#[test]
fn assert_shows_both_sides_of_in() {
    // `in` and `not in` are comparisons too (07), so a failure shows the
    // values of both sides (08).
    let cases: [(&str, &[&str]); 2] = [
        (
            "x = 2\nxs = [1]\nassert x in xs",
            &["assertion failed: x in xs", "x = 2", "xs = [1]"],
        ),
        (
            "m = {a: 1}\nk = \"a\"\nassert k not in m",
            &["assertion failed: k not in m", "k = \"a\"", "m = {a: 1}"],
        ),
    ];
    for (src, wants) in cases {
        let o = exec(src, Opts::default());
        let e = o.error.unwrap_or_else(|| panic!("{src:?}: no error"));
        assert_eq!(e.code, "E0807", "{src:?}");
        let text = e.headline.clone() + "\n" + &e.notes.join("\n");
        for w in wants {
            assert!(text.contains(w), "{src:?}: {text:?} lacks {w:?}");
        }
    }
    check_out(&[(
        "assert 1 in [1]\nassert 2 not in [1]\nprint(\"ok\")",
        "ok\n",
    )]);
    check_code(&[("assert 1 in 2", "E0512")]);
}

/// The whole report, as `fung` prints it.
#[test]
fn assert_report() {
    let (_, err, code) = run("a = 1\nb = 2\nassert a > b");
    assert_eq!(
        err,
        "error[E0807]: assertion failed: a > b\n  --> -e:3:1\n  |\n3 | assert a > b\n  | ^\n  |\n  a = 1\n  b = 2\n call path (innermost first):\n   -e:3       <entry>\n"
    );
    assert_eq!(code, 1);
}

fn with_tests(src: &'static str) -> Setup {
    let opts = Opts {
        file: "t.fung",
        tests: true,
        ..Opts::default()
    };
    match setup(src, opts) {
        Ok(s) => s,
        Err((text, _)) => panic!("{text}"),
    }
}

#[test]
fn test_blocks_register_only_when_requested() {
    on_big_stack(|| {
        let src = "x = 1\ntest \"one\": assert x == 1 ;;\ntest \"two\": assert x == 2 ;;\nprint(\"body\")";
        let (out, _, code) = run(src);
        assert_eq!((out.as_str(), code), ("body\n", 0), "run ignores tests");

        let Setup { rt, out, .. } = with_tests(src);
        rt.run().expect("the body runs");
        assert_eq!(rt.tests(), ["one", "two"]);
        assert_eq!(out.text(), "body\n");
        assert!(rt.call_test(0).is_ok(), "test one");
        match rt.call_test(1) {
            Err(Stop::Error(d)) => assert_eq!(d.code, "E0807"),
            r => panic!("test two: {r:?}"),
        }

        let Setup { rt, .. } = with_tests("x = 1\ntest \"t\": assert x == 1 ;;\ny = [x]\nprint(y)");
        rt.run().expect("the body runs");
        assert!(
            rt.call_test(0).is_ok(),
            "a test sees the variables that existed when it was defined (model C)"
        );

        let Setup { rt, .. } = with_tests("test \"e\": exit(3) ;;");
        rt.run().expect("the body runs");
        assert!(matches!(rt.call_test(0), Err(Stop::Exit(3))), "exit signal");
    });
}

/// `fung test` runs each block on its own: a block's tasks (in a scope inside the
/// block) talk to it over a channel the entry made, a deadlock inside a
/// block is still reported.
#[test]
fn test_blocks_run_one_after_another() {
    on_big_stack(|| {
        let src = "(ch_tx, ch) = channel()\n\
                   test \"talks\":\n  r = scope(fn(s):\n    w = spawn(s, () => recv(ch)! * 2)\n    send(ch_tx, 21)\n    await(w)!\n  ;;)!\n  assert r == 42\n;;\n\
                   test \"stuck\": recv(ch) ;;";
        let Setup { rt, err, .. } = with_tests(src);
        rt.run().expect("the body runs");
        assert!(rt.call_test(0).is_ok(), "the block's task answered");
        assert_eq!(err.text(), "");
        match rt.call_test(1) {
            Err(Stop::Error(d)) => assert_eq!(d.code, "E0702"),
            r => panic!("stuck: {r:?}"),
        }
        // The report shows where the block waits, and that the entry's
        // global still holds the sending end (L7).
        assert_eq!(
            err.text(),
            "error[E0702]: deadlock: all tasks are waiting\n  --> t.fung:10:19\n   |\n10 | test \"stuck\": recv(ch) ;;\n   |                   ^\n   |\n call path (innermost first):\n   t.fung:10  test: stuck\n help: this task waits to receive, and a channel closes only by `close`: it holds the sending end itself (the global `ch_tx`), so close it with `close(ch_tx)` once the last value is sent\n"
        );
        rt.cancel_all();
        rt.wait();
    });
}

#[test]
fn dbg_prints_to_stderr_and_returns_value() {
    let o = exec(
        "xs = [1, 2]\nprint(xs |> map(x => x * 2) |> dbg |> len)\nd = dbg\nprint(d(3))",
        Opts {
            file: "t.fung",
            ..Opts::default()
        },
    );
    assert_eq!(o.code, "");
    assert_eq!(o.out, "2\n3\n");
    assert_eq!(
        o.err,
        "[t.fung:2] xs |> map(x => x * 2) = [2, 4]\ndbg = 3\n"
    );
}

#[test]
fn dbg_inside_interpolation_shows_the_right_text() {
    let o = exec(
        "x = 5\nprint(\"v=${dbg(x + 1)} tail\")",
        Opts {
            file: "t.fung",
            ..Opts::default()
        },
    );
    assert_eq!(o.code, "");
    assert_eq!(
        (o.out.as_str(), o.err.as_str()),
        ("v=6 tail\n", "[t.fung:2] x + 1 = 6\n")
    );
}

#[test]
fn parameter_patterns_run() {
    check_out(&[
        (
            "print(map([(1, 2), (3, 4)], ((a, b)) => a + b))",
            "[3, 7]\n",
        ),
        ("fn f((a, b), c) = a + b + c\nprint(f((1, 2), 3))", "6\n"),
        (
            "fn g({name: n, ...}) = n\nprint(g({name: \"x\", y: 1}))",
            "x\n",
        ),
        (
            "print(map([Ok(1), Ok(2)], (Ok(x)) => x * 10))",
            "[10, 20]\n",
        ),
        (
            "print(map([1, 2], _ => 0), sort_by([(1, \"b\"), (2, \"a\")], ((_, s)) => s))",
            "[0, 0] [(2, \"a\"), (1, \"b\")]\n",
        ),
        ("each(pairs({a: 1}), ((k, v)) => print(k, v))", "a 1\n"),
        (
            "fn h(_x, ...rest) = rest\nfn p([a], y = 2) = a + y\nprint(h(1, 2), p([1]))",
            "[2] 3\n",
        ),
    ]);
    check_code(&[
        ("fn f((a, _b)) = a\nf((1, 2, 3))", "E0602"),
        ("f = ((a, _b)) => a\nf(1)", "E0602"),
        ("fn f((a, _b)) = a\nf(x: 1)", "E0406"),
    ]);
}

/// An assert's comparison fails as the operator does (VM45): at the
/// operator, with its help.
#[test]
fn an_asserts_comparison_is_the_operators() {
    let assert = exec("assert parse_int(\"1\") < 1", Opts::default());
    let plain = exec("x = parse_int(\"1\") < 1\nprint(x)", Opts::default());
    for o in [&assert, &plain] {
        assert_eq!(o.code, "E0501");
        assert!(
            o.err.contains("unwrap it with `!` or `?` first"),
            "{}",
            o.err
        );
    }
    assert!(
        assert.err.contains("-e:1:23") || assert.err.contains(":1:23"),
        "{}",
        assert.err
    );
    let o = exec("assert 1 in 5", Opts::default());
    assert!(o.err.contains(":1:10"), "{}", o.err);
}

/// VM71: an Err that leaves a test block through `?` or `return` is
/// discarded where it leaves, and one at the block's end where it was
/// made. A test block has no caller, so the help does not offer `?`.
#[test]
fn a_test_blocks_discarded_err_is_where_it_left() {
    on_big_stack(|| {
        const HELP: &str = "help: handle it with `!` or `match`, or discard it on purpose: `_ = …`";
        let src = "fn load(p):\n  print(\"load\", p)\n  p == \"b\" then Err(\"no such file\") else Ok(p)\n;;\n\
                   fn both():\n  load(\"b\")\n  nil\n;;\n\
                   test \"question\":\n  a = load(\"a\")?\n  b = load(\"b\")?\n  assert a == \"a\"\n  print(\"end\", b)\n;;\n\
                   test \"return\":\n  if load(\"a\")! == \"a\": return load(\"b\") ;;\n  print(\"end\")\n;;\n\
                   test \"end\":\n  if len(args) == 0:\n    load(\"b\")\n  ;;\n;;\n\
                   test \"middle\":\n  load(\"b\")\n  print(\"end\")\n;;\n\
                   test \"callee\":\n  both()\n;;\n\
                   test \"fine\":\n  a = load(\"a\")?\n  assert a == \"a\"\n;;";
        let Setup { rt, out, .. } = with_tests(src);
        rt.run().expect("the body runs");
        for (i, at, in_block) in [
            (0, "t.fung:11:16", true),
            (1, "t.fung:16:25", true),
            (2, "t.fung:21:5", true),
            (3, "t.fung:25:3", true),
            (4, "t.fung:6:3", false),
        ] {
            let d = match rt.call_test(i) {
                Err(Stop::Error(d)) => d,
                r => panic!("{i}: {r:?}"),
            };
            let report = rt.with_sources(|s| fung_front::diag::format(&d, s));
            assert!(
                report.starts_with(&format!(
                    "error[E0606]: discarded Err: \"no such file\"\n  --> {at}\n"
                )),
                "{i}: {report}"
            );
            assert_eq!(report.contains(HELP), in_block, "{i}: {report}");
            assert_eq!(
                report.contains("`!`, `?` or `match`"),
                !in_block,
                "{i}: {report}"
            );
        }
        assert!(rt.call_test(5).is_ok(), "an Ok under `?` goes on");
        assert!(!out.text().contains("end"), "no block went past its Err");
    });
}
