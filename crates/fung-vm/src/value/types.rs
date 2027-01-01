use super::{Sym, Value, intern};

/// A union of type names made ready to check without allocating (07; P6):
/// the value kinds it takes as bits, and the tag names it takes. A tag
/// name takes a tagged value of that name and the symbol of that name,
/// which is the tag without values (T1).
#[derive(Debug)]
pub struct TypeSet {
    kinds: u32,
    tags: Vec<Sym>,
    /// The union as written, for errors (`int | nil`).
    text: String,
}

const INT: u32 = 1 << 0;
const FLOAT: u32 = 1 << 1;
const SYM: u32 = 1 << 5;

/// The kind bit of each type name `type_name` gives (a tag aside).
fn kind_of_name(name: &str) -> Option<u32> {
    let bit = |i: u32| Some(1 << i);
    match name {
        "int" => Some(INT),
        "float" => Some(FLOAT),
        "bool" => bit(2),
        "nil" => bit(3),
        "str" => bit(4),
        "sym" => Some(SYM),
        "dur" => bit(6),
        "time" => bit(7),
        "list" => bit(8),
        "map" => bit(9),
        "tuple" => bit(10),
        "range" => bit(11),
        "fn" => bit(12),
        "module" => bit(13),
        "task" => bit(14),
        "scope" => bit(15),
        "atom" => bit(16),
        "sender" => bit(17),
        "receiver" => bit(18),
        "file" => bit(19),
        _ => None,
    }
}

/// The kind bit of a value; 0 for a tagged value (its name decides).
fn kind_of(v: &Value) -> u32 {
    let bit = |i: u32| 1 << i;
    match v {
        Value::Int(_) => INT,
        Value::Float(_) => FLOAT,
        Value::Bool(_) => bit(2),
        Value::Nil => bit(3),
        Value::Str(_) => bit(4),
        Value::Sym(_) => SYM,
        Value::Dur(_) => bit(6),
        Value::Time(_) => bit(7),
        Value::List(_) => bit(8),
        Value::Map(_) => bit(9),
        Value::Tuple(_) => bit(10),
        Value::Range(_) => bit(11),
        Value::Closure(_) | Value::Native(_) => bit(12),
        Value::Module(_) => bit(13),
        Value::Task(_) => bit(14),
        Value::Scope(_) => bit(15),
        Value::Atom(_) => bit(16),
        Value::Sender(_) => bit(17),
        Value::Receiver(_) => bit(18),
        Value::File(_) => bit(19),
        Value::Conn(_) => bit(20),
        Value::Listener(_) => bit(21),
        Value::Tag(_) => 0,
    }
}

/// The kinds a union of built-in type names takes (`"str | nil"`), for a
/// native's parameter: `num` is an int or a float. A name that is no
/// built-in type is a mistake in the table.
pub fn kinds(types: &str) -> u32 {
    types
        .split('|')
        .map(str::trim)
        .map(|name| match name {
            "num" => INT | FLOAT,
            // the socket values of `_native.net`, which no annotation names
            "conn" => 1 << 20,
            "listener" => 1 << 21,
            _ => kind_of_name(name).unwrap_or_else(|| panic!("no type `{name}`")),
        })
        .fold(0, |a, b| a | b)
}

/// The help for a sending end given where a receiving end is taken (a
/// parameter of `types` that names `receiver`): the fix is the other
/// end, whichever function was called (VA39).
fn sender_help(types: &str, v: &Value) -> Option<&'static str> {
    (matches!(v, Value::Sender(_)) && types.split('|').any(|t| t.trim() == "receiver"))
        .then_some("a sending end (`tx`) cannot be read; go over the receiving end (`rx`)")
}

/// The help of E0403 for the value `v` given to a parameter of `types`:
/// `sender_help`, or the function that reads text when text was given
/// where a number or a duration is taken (D196).
pub fn arg_help(types: &str, v: &Value) -> Option<String> {
    match sender_help(types, v) {
        Some(h) => Some(h.to_string()),
        None if matches!(v, Value::Str(_)) => fung_front::resolve::text_help(types, "str"),
        None => None,
    }
}

/// Whether `v` is of one of `kinds` (`kinds`).
#[inline]
pub fn has_kind(kinds: u32, v: &Value) -> bool {
    kinds & kind_of(v) != 0
}

impl TypeSet {
    /// `num` takes an int or a float; a name that starts
    /// with an uppercase letter is a tag (01). Any other name matches
    /// nothing, as no value has it.
    pub fn new(alts: &[String]) -> TypeSet {
        let mut t = TypeSet {
            kinds: 0,
            tags: Vec::new(),
            text: alts.join(" | "),
        };
        for a in alts {
            match a.as_str() {
                "num" => t.kinds |= INT | FLOAT,
                name if name.chars().next().is_some_and(char::is_uppercase) => {
                    t.tags.push(intern(name));
                }
                name => t.kinds |= kind_of_name(name).unwrap_or(0),
            }
        }
        t
    }

    /// A tag name also takes its symbol (07, T1), `Ok` and `Err` too (D123).
    pub fn matches(&self, v: &Value) -> bool {
        match v {
            Value::Tag(tag) => self.tags.contains(&tag.name),
            Value::Sym(s) => self.kinds & SYM != 0 || self.tags.contains(s),
            _ => self.kinds & kind_of(v) != 0,
        }
    }

    /// The union as written.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Whether `v` satisfies a union of type names; `None` means unchecked.
pub fn matches_type(v: &Value, alts: Option<&[String]>) -> bool {
    alts.is_none_or(|a| TypeSet::new(a).matches(v))
}

#[cfg(test)]
mod tests {
    use super::{kind_of_name, matches_type};
    use crate::value::{Sym, Tag, Value, intern};
    use std::rc::Rc;

    fn tag(name: Sym, args: Vec<Value>) -> Value {
        Value::Tag(Rc::new(Tag {
            name,
            args: args.into(),
        }))
    }

    /// The annotation `Ok`/`Err` is a tag name like any other (D123): it
    /// takes the results and the symbol of that name (T1).
    #[test]
    fn result_annotations_take_the_tag_and_its_symbol() {
        let t = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ok1 = tag(Sym::OK, vec![Value::Int(1)]);
        let err1 = tag(Sym::ERR, vec![Value::Int(1)]);
        let ok_sym = Value::Sym(Sym::OK);
        let res = t(&["Ok", "Err"]);
        assert!(matches_type(&ok1, Some(&res)));
        assert!(matches_type(&err1, Some(&res)));
        assert!(matches_type(&ok_sym, Some(&res)));
        assert!(matches_type(&ok_sym, Some(&t(&["Ok", "sym"]))));
        assert!(!matches_type(&ok1, Some(&t(&["any"]))));
        let red = intern("Red");
        assert!(matches_type(&Value::Sym(red), Some(&t(&["Red"]))));
        assert!(matches_type(
            &tag(red, vec![Value::Int(1), Value::Int(2)]),
            Some(&t(&["Red"]))
        ));
    }

    /// The VM knows the type names the front end takes, and no others
    /// (VA17: `conn` and `listener` stay out of annotations, 07).
    #[test]
    fn type_names_match_the_front_end() {
        for name in fung_front::resolve::BUILTIN_TYPES {
            let known = kind_of_name(name).is_some() || *name == "num";
            assert!(known, "{name} has no kind bit");
        }
        for name in ["conn", "listener", "tag", "native"] {
            assert!(kind_of_name(name).is_none(), "{name} is not a type name");
        }
    }
}
