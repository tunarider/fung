use std::rc::Rc;

use fung_front::diag::{Arg, Diag, error};
use fung_front::source::{FileId, Pos};

use super::dur::{add_dur, div_dur, scale_dur, sub_dur};
use super::time::{add_time_dur, sub_time_dur, sub_times};
use super::{Text, Value, type_name};
use crate::prelude::MAX_CHARS;

/// A position-less location; the VM fills the real one in with `with_pos`.
pub(super) fn no_pos() -> Pos {
    Pos {
        file: FileId(0),
        line: 0,
        col: 0,
    }
}

pub(super) fn type_error(verb: &str, a: &str, b: &str) -> Diag {
    error(
        "E0501",
        no_pos(),
        vec![
            Arg::Str(verb.into()),
            Arg::Str(a.into()),
            Arg::Str(b.into()),
        ],
    )
}

pub(super) fn overflow() -> Diag {
    error("E0503", no_pos(), vec![])
}

pub(super) fn divzero() -> Diag {
    error("E0502", no_pos(), vec![])
}

pub(super) fn compare_error(a: &Value, b: &Value) -> Diag {
    type_error("compare", &type_name(a), &type_name(b))
}

/// Both ints stay ints, otherwise both become floats.
enum Num {
    Ints(i64, i64),
    Floats(f64, f64),
}

/// An int meeting a float in arithmetic, as the float it equals: one past
/// 2^53 that a float cannot hold is E0523 (D48), never a silent rounding.
/// `float(n)` rounds on purpose.
pub(crate) fn exact_float(i: i64) -> Result<f64, Diag> {
    let f = i as f64;
    // 2^63 is where i64::MAX rounds to, and no i64 is.
    if f < 9223372036854775808.0 && f as i64 == i {
        Ok(f)
    } else {
        Err(error("E0523", no_pos(), vec![Arg::Int(i)]))
    }
}

fn numeric(verb: &str, a: &Value, b: &Value) -> Result<Num, Diag> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(Num::Ints(*x, *y)),
        (Value::Int(x), Value::Float(y)) => Ok(Num::Floats(exact_float(*x)?, *y)),
        (Value::Float(x), Value::Int(y)) => Ok(Num::Floats(*x, exact_float(*y)?)),
        (Value::Float(x), Value::Float(y)) => Ok(Num::Floats(*x, *y)),
        _ => Err(type_error(verb, &type_name(a), &type_name(b))),
    }
}

/// Rejects Inf and NaN: fung values have neither.
fn finite(f: f64) -> Result<Value, Diag> {
    if f.is_finite() {
        Ok(Value::Float(f))
    } else {
        Err(error("E0504", no_pos(), vec![]))
    }
}

/// E0806 for a string past the limit of `MAX_CHARS` characters (02).
pub(crate) fn too_many_chars() -> Diag {
    error(
        "E0806",
        no_pos(),
        vec![Arg::Str("characters".into()), Arg::Int(MAX_CHARS)],
    )
}

/// Whether strings of these parts together stay within the string limit.
/// Bytes bound the characters from above, so the characters are counted
/// only past it.
fn chars_fit(parts: &[&[u8]]) -> bool {
    let fits = |n: usize| n as u64 <= MAX_CHARS as u64;
    fits(parts.iter().map(|p| p.len()).sum())
        || fits(parts.iter().map(|p| fung_front::text::char_count(p)).sum())
}

/// E0806 for a text past the string limit: the remembered character
/// count is used, so a text is counted once for good (VA26).
pub(crate) fn check_text(s: &Text) -> Result<(), Diag> {
    if s.byte_len() as u64 <= MAX_CHARS as u64 || s.char_len() as u64 <= MAX_CHARS as u64 {
        Ok(())
    } else {
        Err(too_many_chars())
    }
}

/// E0806 for a string the VM built past the string limit (interpolation).
pub(crate) fn check_chars(s: &[u8]) -> Result<(), Diag> {
    if chars_fit(&[s]) {
        Ok(())
    } else {
        Err(too_many_chars())
    }
}

/// What a native returns keeps to the string limit (VA9, 02 "크기 한도"):
/// a string, or one a tag holds (`Ok(text)`), whoever made it, whether
/// built (`str`, `upper`) or read from outside (`fs.read`). One length test
/// for any string within the limit in bytes; maps and lists are not walked
/// (a native that returns a map of outside text checks it itself).
pub(crate) fn check_returned(v: &Value) -> Result<(), Diag> {
    match v {
        Value::Str(s) => check_text(s),
        Value::Tag(t) => t.args.iter().try_for_each(|a| match a {
            Value::Str(s) => check_text(s),
            _ => Ok(()),
        }),
        _ => Ok(()),
    }
}

/// E0806 for `x + y` past the string limit.
fn check_sum(x: &Text, y: &Text) -> Result<(), Diag> {
    let bytes = x.byte_len() as u64 + y.byte_len() as u64;
    if bytes > MAX_CHARS as u64 && (x.char_len() + y.char_len()) as u64 > MAX_CHARS as u64 {
        return Err(too_many_chars());
    }
    Ok(())
}

/// `x + y` on two strings with `x` given away: a string no other value
/// holds grows in place, so `s = s + t` in a loop copies `s` only when
/// its room runs out (VA32). A long one that another value holds is not
/// copied either: `y` is joined to it (D192, `Text::join`).
pub(crate) fn add_text(mut x: Rc<Text>, y: &Text) -> Result<Value, Diag> {
    check_sum(&x, y)?;
    if let Some(t) = Rc::get_mut(&mut x)
        && t.append(y)
    {
        return Ok(Value::Str(x));
    }
    if let Some(t) = Text::join(&x, y) {
        return Ok(Value::Str(Rc::new(t)));
    }
    Ok(Value::Str(Rc::new(Text::concat(&x, y))))
}

pub fn add(a: &Value, b: &Value) -> Result<Value, Diag> {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => {
            check_sum(x, y)?;
            return Ok(Value::Str(Rc::new(Text::concat(x, y))));
        }
        (Value::Dur(x), Value::Dur(y)) => return add_dur(*x, *y),
        (Value::Time(t), Value::Dur(d)) | (Value::Dur(d), Value::Time(t)) => {
            return add_time_dur(t, *d);
        }
        (Value::List(x), Value::List(y)) => {
            // An empty side returns the other operand itself.
            if y.is_empty() {
                return Ok(a.clone());
            }
            if x.is_empty() {
                return Ok(b.clone());
            }
            // The list limit holds for `+` as for every list built (D63).
            if (x.len() as u64).saturating_add(y.len() as u64) > crate::native::nat::MAX_ELEMENTS {
                return Err(error(
                    "E0806",
                    no_pos(),
                    vec![
                        Arg::Str("elements".into()),
                        Arg::Int(crate::native::nat::MAX_ELEMENTS as i64),
                    ],
                ));
            }
            return Ok(Value::List(Rc::new(x.concat(y))));
        }
        (Value::Str(_) | Value::Dur(_) | Value::List(_) | Value::Time(_), _) => {
            return Err(add_error(
                type_error("add", &type_name(a), &type_name(b)),
                a,
                b,
            ));
        }
        _ => {}
    }
    match numeric("add", a, b).map_err(|d| add_error(d, a, b))? {
        Num::Floats(x, y) => finite(x + y),
        Num::Ints(x, y) => x.checked_add(y).map(Value::Int).ok_or_else(overflow),
    }
}

/// A `+` of text and another value says how to join them (SP7): there is
/// no implicit conversion, and this is the type error met most often.
fn add_error(d: Diag, a: &Value, b: &Value) -> Diag {
    if matches!(a, Value::Str(_)) != matches!(b, Value::Str(_)) {
        d.with_help("put the value into the text with `\"${…}\"`, or convert it with `str(…)`")
    } else {
        d
    }
}

pub fn sub(a: &Value, b: &Value) -> Result<Value, Diag> {
    if let Value::Time(x) = a {
        return match b {
            Value::Dur(y) => sub_time_dur(x, *y),
            Value::Time(y) => sub_times(x, y),
            _ => Err(type_error("subtract", &type_name(a), &type_name(b))),
        };
    }
    if let Value::Dur(x) = a {
        return match b {
            Value::Dur(y) => sub_dur(*x, *y),
            _ => Err(type_error("subtract", &type_name(a), &type_name(b))),
        };
    }
    match numeric("subtract", a, b)? {
        Num::Floats(x, y) => finite(x - y),
        Num::Ints(x, y) => x.checked_sub(y).map(Value::Int).ok_or_else(overflow),
    }
}

pub fn mul(a: &Value, b: &Value) -> Result<Value, Diag> {
    if let Value::Dur(d) = a {
        return scale_dur(*d, b);
    }
    if let Value::Dur(d) = b {
        // the error names the operands as written (VA75)
        return scale_dur(*d, a).map_err(|e| match matches!(a, Value::Int(_) | Value::Float(_)) {
            true => e,
            false => type_error("multiply", &type_name(a), &type_name(b)),
        });
    }
    match numeric("multiply", a, b)? {
        Num::Floats(x, y) => finite(x * y),
        Num::Ints(x, y) => x.checked_mul(y).map(Value::Int).ok_or_else(overflow),
    }
}

/// `/`: always a float for numbers; a duration divided by a number stays a
/// duration, and by a duration is a float: the number in that unit (07).
pub fn div(a: &Value, b: &Value) -> Result<Value, Diag> {
    if let (Value::Dur(x), Value::Dur(y)) = (a, b) {
        return dur_ratio(*x, *y);
    }
    if let Value::Dur(d) = a {
        return div_dur(*d, b);
    }
    let (x, y) = match numeric("divide", a, b)? {
        // Float arithmetic like the mixed operators: an int a float
        // cannot hold is not rounded on the way in (VA41, D48).
        Num::Ints(x, y) => (exact_float(x)?, exact_float(y)?),
        Num::Floats(x, y) => (x, y),
    };
    if y == 0.0 {
        return Err(divzero());
    }
    finite(x / y)
}

/// `dur / dur` (07): the exact quotient of the two nanosecond counts,
/// rounded once to the nearest float (D120, VA86). The dividend is
/// shifted up until the integer quotient has at least 64 bits, more than
/// a float keeps; a remainder is a bit below them all, so it only breaks
/// a tie, and the one rounding is the conversion to a float. Scaling
/// back by the power of two is exact.
fn dur_ratio(x: i64, y: i64) -> Result<Value, Diag> {
    if y == 0 {
        return Err(divzero());
    }
    if x == 0 {
        return Ok(Value::Float(0.0));
    }
    let (n, d) = (u128::from(x.unsigned_abs()), u128::from(y.unsigned_abs()));
    // `n << shift` has its top bit at 126: the quotient by `d` <= 2^63 is
    // at least 2^63 and below 2^127
    let shift = n.leading_zeros() - 1;
    let n = n << shift;
    let mut q = n / d;
    if !n.is_multiple_of(d) {
        q |= 1;
    }
    // 2^-shift, exactly: the quotient is between 2^-63 and 2^63
    let scale = f64::from_bits(u64::from(1023 - shift) << 52);
    let f = q as f64 * scale;
    Ok(Value::Float(if (x < 0) != (y < 0) { -f } else { f }))
}

/// `//` on ints, by the floor rule (07); `y` is not zero.
pub(crate) fn floor_div_i64(x: i64, y: i64) -> Result<i64, Diag> {
    if x == i64::MIN && y == -1 {
        return Err(overflow());
    }
    let mut q = x / y;
    if x % y != 0 && (x < 0) != (y < 0) {
        q -= 1;
    }
    Ok(q)
}

/// `%` on ints, paired with `floor_div_i64`; `y` is not zero.
pub(crate) fn rem_i64(x: i64, y: i64) -> i64 {
    if x == i64::MIN && y == -1 {
        return 0;
    }
    let mut r = x % y;
    if r != 0 && (r < 0) != (y < 0) {
        r += y;
    }
    r
}

/// `//`: floor division; ints stay ints, and a duration by a duration is
/// an int (07).
pub fn floor_div(a: &Value, b: &Value) -> Result<Value, Diag> {
    if let (Value::Dur(x), Value::Dur(y)) = (a, b) {
        if *y == 0 {
            return Err(divzero());
        }
        return floor_div_i64(*x, *y).map(Value::Int);
    }
    // `//` names itself (VA85): a duration is divided by a number, with `/`.
    let nums = numeric("floor-divide", a, b).map_err(|d| {
        if matches!((a, b), (Value::Dur(_), Value::Int(_) | Value::Float(_))) {
            d.with_help("a duration is divided by a number with `/`")
        } else {
            d
        }
    })?;
    match nums {
        Num::Floats(x, y) => {
            if y == 0.0 {
                return Err(divzero());
            }
            finite(float_divmod(x, y).0)
        }
        Num::Ints(x, y) => {
            if y == 0 {
                return Err(divzero());
            }
            floor_div_i64(x, y).map(Value::Int)
        }
    }
}

/// `%`, paired with `//`: the result has the sign of the divisor. A
/// duration by a duration is a duration (07).
pub fn rem(a: &Value, b: &Value) -> Result<Value, Diag> {
    if let (Value::Dur(x), Value::Dur(y)) = (a, b) {
        if *y == 0 {
            return Err(divzero());
        }
        return Ok(Value::Dur(rem_i64(*x, *y)));
    }
    match numeric("take the remainder of", a, b)? {
        Num::Floats(x, y) => {
            if y == 0.0 {
                return Err(divzero());
            }
            finite(float_divmod(x, y).1)
        }
        Num::Ints(x, y) => {
            if y == 0 {
                return Err(divzero());
            }
            Ok(Value::Int(rem_i64(x, y)))
        }
    }
}

/// Float `//` and `%` together, as CPython's `float_divmod` does: the
/// remainder comes from `fmod`, which is exact, and takes the divisor's
/// sign; the quotient is `(x - m) / y` snapped to the nearest integer.
/// Flooring the rounded `x / y` instead can leave a remainder larger than
/// the divisor and of the other sign. `y` is not zero.
fn float_divmod(x: f64, y: f64) -> (f64, f64) {
    let mut m = x % y;
    let mut div = (x - m) / y;
    if m != 0.0 {
        if (y < 0.0) != (m < 0.0) {
            m += y;
            div -= 1.0;
        }
    } else {
        // A zero remainder takes the divisor's sign too.
        m = 0.0_f64.copysign(y);
    }
    let q = if div != 0.0 {
        let q = div.floor();
        if div - q > 0.5 { q + 1.0 } else { q }
    } else {
        // A zero quotient takes the sign of the true quotient.
        0.0_f64.copysign(x / y)
    };
    (q, m)
}

/// `**`: int ** non-negative int stays int (checked), int ** negative int
/// is E0524 (D49: the result type does not follow the exponent's value),
/// otherwise float. Zero to a negative float power is a division by zero
/// (E0502, VA14).
pub fn pow(a: &Value, b: &Value) -> Result<Value, Diag> {
    let n = numeric("raise", a, b)?;
    if let Num::Ints(x, y) = n
        && y < 0
    {
        return Err(error("E0524", no_pos(), vec![Arg::Int(x), Arg::Int(y)]));
    }
    let (base_zero, exp_negative) = match n {
        Num::Floats(x, y) => (x == 0.0, y < 0.0),
        Num::Ints(x, y) => (x == 0, y < 0),
    };
    if base_zero && exp_negative {
        return Err(divzero());
    }
    match n {
        Num::Floats(x, y) => finite(x.powf(y)),
        Num::Ints(base, exp) => {
            let (mut result, mut base, mut exp) = (1i64, base, exp);
            while exp > 0 {
                if exp & 1 == 1 {
                    result = result.checked_mul(base).ok_or_else(overflow)?;
                }
                exp >>= 1;
                if exp > 0 {
                    base = base.checked_mul(base).ok_or_else(overflow)?;
                }
            }
            Ok(Value::Int(result))
        }
    }
}

pub fn neg(a: &Value) -> Result<Value, Diag> {
    match a {
        Value::Int(x) => x.checked_neg().map(Value::Int).ok_or_else(overflow),
        Value::Float(x) => Ok(Value::Float(-x)),
        // every duration has its negation (D179)
        Value::Dur(x) => super::dur::fit(x.checked_neg()),
        _ => Err(error(
            "E0506",
            no_pos(),
            vec![Arg::Str("negate".into()), Arg::Str(type_name(a))],
        )),
    }
}

/// `!` requires a bool: there is no truthiness.
pub fn not(a: &Value) -> Result<Value, Diag> {
    match a {
        Value::Bool(b) => Ok(Value::Bool(!b)),
        _ => Err(error("E0505", no_pos(), vec![Arg::Str(type_name(a))])),
    }
}
