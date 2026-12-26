//! Rust-only repair: an inline helper's argument that is a record member, passed by address and read where the helper uses it.
//!
//! ```text
//! static inline s16 at(O *o, s32 r) {            static inline s16 at(O *o, s8 *r) {
//!     if ((o->x1C ^ r) & 1) ..                       if ((o->x1C ^ *r) & 1) ..
//! }                                        ->    }
//! b->x = at(o, p->row);                          static inline s16 at_u8(O *o, u8 *r) { .. }
//! b->y = at(o, q->row);                          b->x = at(o, &p->row);  b->y = at_u8(o, &q->row);
//! ```
//!
//! By value, the argument's load is the first instruction of the inlined body, before every load of the body's own, and the
//! scheduler breaks ties by that order. By address the load stands at its use. The member's type then matters, so a helper
//! called with members of several types gets one copy for each.
//!
//! Case: an N64 bubble game's shot stepper (SN GCC 2.7.2 -G0 -mips3 -O2, 391 instructions): 150 -> 0.
//!
//! Faithfulness: the parameter is read once and never changed; nothing before the read stores through memory or calls, so
//! the member still holds what the call passed; every call in the file is in this function and passes a plain
//! `pointer->member`, whose record and type are in the file, and never a bit-field.
//!
//! Rule capability considered: a rule's helper sites edit helper bodies. This changes a parameter list, copies the helper
//! once for each argument type and edits every call's argument by its position.
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::rules::declared_type_text;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inline_helper_argument_by_address",
    families: &["inline_helper_argument_by_address"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inline_helper_argument_by_address";
type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn closing(clean: &[char], open: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0i32;
    clean.iter().enumerate().skip(open).find_map(|(i, &c)| {
        depth += (c == pair.0) as i32 - (c == pair.1) as i32;
        (depth == 0).then_some(i)
    })
}

/// The scalar type `member` has in the record type `record`, from the file's own definition.
fn member_type(clean: &[char], record: &str, member: &str) -> Option<String> {
    let mut bodies = vec![];
    for m in finditer(&re(&format!(r"\bstruct(?:\s+(?P<t>{IDENT}))?\s*\{{")), clean, 0, clean.len()) {
        let (open, tag) = (m[1]? - 1, m[2].map(|a| text(slice(clean, a, m[3].unwrap()))));
        let close = closing(clean, open, ('{', '}'))?;
        let after = re(&format!(r"^\s*(?P<n>{IDENT})\s*;")).search(slice(clean, close + 1, clean.len()), 0).map(|n| text(group(&clean[close + 1..], &n, 1)));
        if after.as_deref() == Some(record) || tag.is_some_and(|t| format!("struct {t}") == record) {
            bodies.push((open + 1, close));
        }
    }
    let [(from, to)] = bodies[..] else { return None };
    let body = &clean[from..to];
    if body.contains(&'{') {
        return None;
    }
    let line = re(&format!(r"(?:^|;)\s*(?P<t>{IDENT})\s+(?:{IDENT}\s*(?:\[[^\]]*\])?\s*,\s*)*{member}\s*(?=[,;])")).search(body, 0)?;
    Some(text(group(body, &line, 1)))
}

struct Param {
    at: usize,
    name: String,
    /// where its type starts and its name ends
    span: (usize, usize),
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let end = part.end.min(clean.len());
    let heads = finditer(
        &re(&format!(r"(?m)^[ \t]*(?:static\s+(?:inline|__inline__|__inline)|(?:inline|__inline__|__inline)\s+static)\s+[\w\s*]*?\b(?P<h>{IDENT})\s*\((?P<p>[^()]*)\)\s*\{{")),
        clean,
        0,
        part.opening,
    );
    let mut out = vec![];
    for m in &heads {
        let (Some(from), Some(stop), Some(list)) = (m[0], m[1], m[4]) else { continue };
        let Some(close) = closing(clean, stop - 1, ('{', '}')) else { continue };
        for (k, (a, b)) in split_args(group(clean, m, 2)).into_iter().enumerate() {
            let one = slice(clean, list + a, list + b);
            let Some(p) = re(&format!(r"^\s*(?P<t>{IDENT}\s+(?P<n>{IDENT}))\s*$")).search(one, 0) else { continue };
            let param = Param { at: k, name: text(group(one, &p, 2)), span: (list + a + p[2].unwrap(), list + a + p[3].unwrap()) };
            if let Some(child) = by_address(source, clean, (part.opening, end), (from, stop, close), &text(group(clean, m, 1)), &param) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

fn by_address(source: &[char], clean: &[char], (opening, end): (usize, usize), (from, stop, close): (usize, usize, usize), helper: &str, param: &Param) -> Option<Text> {
    let word = |n: &str, a: usize, b: usize| finditer(&re(&format!(r"(?<![\w.>]){n}\b")), clean, a, b);
    let reads = word(&param.name, stop, close);
    let [read] = &reads[..] else { return None };
    let (ra, rb) = (read[0]?, read[1]?);
    let before = slice(clean, stop, ra);
    let changed = re(r"^\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)").search(slice(clean, rb, close), 0).is_some() || re(r"(?:\+\+|--|(?:^|[=(,;{}?:])\s*&)\s*$").search(before, 0).is_some();
    // a store through memory or a call may change the member first; a loop would read it again
    let stores = re(r"(?:\]|(?:->|\.)\s*\w+)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:^|[;{}])\s*\*[^;=]*=(?!=)|\+\+|--").search(before, 0).is_some();
    let calls = finditer(&re(&format!(r"\b(?P<c>{IDENT})\s*\(")), before, 0, before.len()).iter().any(|c| !matches!(text(group(before, c, 1)).as_str(), "if" | "switch" | "return" | "sizeof"));
    if changed || stores || calls || re(r"\b(?:for|while|do|goto)\b").search(slice(clean, stop, close), 0).is_some() {
        return None;
    }
    let function = slice(clean, opening, end);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut types: Vec<String> = vec![];
    let uses = word(helper, 0, clean.len());
    for u in &uses {
        let (a, b) = (u[0]?, u[1]?);
        if from <= a && a < stop {
            continue;
        }
        if a < opening || a >= end || clean.get(b) != Some(&'(') {
            return None;
        }
        let shut = closing(clean, b, ('(', ')'))?;
        let args = split_args(slice(clean, b + 1, shut));
        let &(x, y) = args.get(param.at)?;
        let argument = slice(clean, b + 1 + x, b + 1 + y);
        let parts = re(&format!(r"^\s*(?P<l>(?P<b>{IDENT})->(?P<m>{IDENT}))\s*$")).search(argument, 0)?;
        let base = declared_type_text(function, group(argument, &parts, 2)).or_else(|| declared_type_text(slice(clean, close, opening), group(argument, &parts, 2)))?;
        let kind = member_type(clean, base.strip_suffix(" *")?, &text(group(argument, &parts, 3)))?;
        let which = types.iter().position(|t| t == &kind).unwrap_or_else(|| {
            types.push(kind.clone());
            types.len() - 1
        });
        if which > 0 {
            edits.push((a, b, cs(&format!("{helper}_{kind}"))));
        }
        let at = b + 1 + x + parts[2]?;
        edits.push((at, at, cs("&")));
    }
    if types.is_empty() || types[1..].iter().any(|t| !word(&format!("{helper}_{t}"), 0, clean.len()).is_empty()) {
        return None;
    }
    let copy = |kind: &str, called: &str| {
        let named = word(helper, from, stop)[0][0].unwrap();
        text(&edit(
            source,
            &[
                (named, named + helper.chars().count(), cs(called)),
                (param.span.0, param.span.1, cs(&format!("{kind} *{}", param.name))),
                (ra, rb, cs(&format!("*{}", param.name))),
            ],
        ))
        .chars()
        .skip(from)
        .take(close + 1 - from + called.chars().count() - helper.chars().count() + format!("{kind} *{}", param.name).chars().count() + 1 - (param.span.1 - param.span.0))
        .collect::<String>()
    };
    let all: Vec<String> = types.iter().enumerate().map(|(i, t)| copy(t, &if i == 0 { helper.to_string() } else { format!("{helper}_{t}") })).collect();
    edits.push((from, close + 1, cs(&all.join("\n"))));
    edits.sort_by_key(|e| (e.0, e.1));
    Some(edit(source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    match name {
        "inline_helper_argument_by_address.variants" => Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPES: &str = "typedef struct { s8 col, row; } P;\ntypedef struct { u8 col, row; } Q;\ntypedef struct { s32 k; } O;\n";
    const AT: &str = "static inline s16 at(O *o, s32 r) {\n    s32 k = o->k;\n    if ((k ^ r) & 1) {\n        return k;\n    }\n    return 0;\n}\n";

    fn child(helper: &str, body: &str) -> Option<String> {
        variants(&cs(&format!("{TYPES}{helper}void f(O *o, P *p, Q *q) {{\n{body}}}\n")), &cs("f")).first().map(|c| text(&c.1))
    }

    #[test]
    fn one_copy_of_the_helper_for_each_member_type() {
        let c = child(AT, "    o->k = at(o, p->row);\n    o->k = at(o, q->row);\n").unwrap();
        let first = AT.replace("s32 r", "s8 *r").replace("^ r", "^ *r");
        let second = AT.replace("s32 r", "u8 *r").replace("^ r", "^ *r").replace(" at(", " at_u8(");
        assert_eq!(c, format!("{TYPES}{}\n{second}void f(O *o, P *p, Q *q) {{\n    o->k = at(o, &p->row);\n    o->k = at_u8(o, &q->row);\n}}\n", first.trim_end()));
    }

    #[test]
    fn nothing_when_the_member_may_have_changed_or_is_no_member() {
        assert!(child(AT, "    o->k = at(o, p->row + 1);\n").is_none());
        assert!(child(&AT.replace("s32 k = o->k;", "s32 k = o->k;\n    o->k = 0;"), "    o->k = at(o, p->row);\n").is_none());
        assert!(child(&AT.replace("s32 k = o->k;", "s32 k = g(o);"), "    o->k = at(o, p->row);\n").is_none());
        assert!(child(&AT.replace("return 0", "return r"), "    o->k = at(o, p->row);\n").is_none());
    }
}
