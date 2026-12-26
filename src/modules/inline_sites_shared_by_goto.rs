//! Rust-only repair: one inline setter called at the end of many arms, opened so that the arms share one copy by `goto`.
//!
//! `if (a) { setState(o, f); } else if (b) { setState(o, g); } ..`, where `setState` finds an object through a handle
//! first (`p = o->h ? resolve(o->h) : 0`), is one copy of that code per arm, and GCC's cross-jumping merges them only
//! partly: the arms' tails meet, but a branch of the merged lookup goes past the block it should land on, and no
//! spelling of the helper moves it. Written out once with the merging the target shows (the first arm reads the handle
//! and jumps into the last arm's lookup, the arms between jump to the first arm's read) it is exact: a 380-instruction
//! GBA input handler (old_agbcc -mthumb-interwork -O2) with six such arms, 10 -> 0.
//!
//! The helper takes the object and a value, and is a lookup (its own inline, or written in its body) and what follows
//! it. Sites are whole statements after which every arm goes to the same place. The lookup's result keeps one never-true
//! test behind the join, and its own arm a never-true call that doesn't return, which hold the branches apart until the
//! last jump pass; children are offered with both, each alone and neither.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inline_sites_shared_by_goto",
    families: &["inline_sites_shared_by_goto"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inline_sites_shared_by_goto";
/// Fewer sites are what the ordinary merge already gets right.
const SITES: std::ops::RangeInclusive<usize> = 3..=16;
const PREFIX: &str = "shared_";

fn text(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn blanks(t: &[char], mut at: usize) -> usize {
    while t.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// One past the bracket closing the one at `open`.
pub fn past(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn word_at(t: &[char], at: usize, word: &str) -> bool {
    let end = at + word.len();
    t.len() >= end && t[at..end].iter().copied().eq(word.chars()) && !t.get(end).is_some_and(|c| c.is_alphanumeric() || *c == '_')
}

/// One past the statement at `at` (an `if` with all its arms).
pub fn statement(t: &[char], at: usize) -> Option<usize> {
    let at = blanks(t, at);
    if t.get(at) == Some(&'{') {
        return past(t, at);
    }
    for word in ["if", "while", "for", "switch"] {
        if word_at(t, at, word) {
            let mut end = statement(t, past(t, blanks(t, at + word.len()))?)?;
            while word == "if" && word_at(t, blanks(t, end), "else") {
                end = statement(t, blanks(t, end) + 4)?;
            }
            return Some(end);
        }
    }
    let mut i = at;
    while i < t.len() {
        match t[i] {
            '(' | '[' | '{' => i = past(t, i)?,
            ';' => return Some(i + 1),
            '}' => return None,
            _ => i += 1,
        }
    }
    None
}

/// Where control goes after the statement that ends at `at`: out of every `if` arm it is the last of.
fn onward(t: &[char], mut at: usize, body: usize) -> Option<usize> {
    loop {
        at = blanks(t, at);
        if word_at(t, at, "else") {
            at = statement(t, at + 4)?;
        } else if t.get(at) == Some(&'}') {
            let mut depth = 0i64;
            let open = (body..at).rev().find(|&i| {
                depth += match t[i] { '}' => 1, '{' => -1, _ => 0 };
                depth < 0
            });
            // (the function's own end, or a loop's or switch's: control goes there, not past it)
            let Some(open) = open else { return Some(at) };
            let mut head = open;
            while head > body && t[head - 1].is_whitespace() {
                head -= 1;
            }
            let plain = head > body && (t[head - 1] == ')' || text(&t[head.saturating_sub(4)..head]) == "else");
            if !plain {
                return Some(at);
            }
            if t[head - 1] == ')' {
                let mut depth = 0i64;
                let paren = (body..head).rev().find(|&i| {
                    depth += match t[i] { ')' => 1, '(' => -1, _ => 0 };
                    depth == 0
                })?;
                if !text(&t[body..paren]).trim_end().ends_with("if") {
                    return Some(at);
                }
            }
            at += 1;
        } else {
            return Some(at);
        }
    }
}

/// `word` as `by` wherever it is a name of its own (not a member).
pub fn rename(t: &str, word: &str, by: &str) -> String {
    let t = cs(t);
    let mut out = String::new();
    let mut last = 0;
    for m in finditer(&re(&format!(r"(?<![\w.])(?<!->){word}\b")), &t, 0, t.len()) {
        out.push_str(&text(&t[last..m[0].unwrap()]));
        out.push_str(by);
        last = m[1].unwrap();
    }
    out + &text(&t[last..])
}

/// A private inline function: its parameters as (declaration, name) and the text between its braces.
fn helper(t: &[char], name: &str, before: usize) -> Option<(Vec<(String, String)>, String)> {
    let found = finditer(&re(&format!(r"\b(?:static|inline|__inline__|__inline)\b[^;{{}}()]*?\b{name}\s*\(")), t, 0, before);
    let m = found.first().filter(|_| found.len() == 1)?;
    let open = m[1]? - 1;
    let close = past(t, open)?;
    let brace = blanks(t, close);
    if t.get(brace) != Some(&'{') {
        return None;
    }
    let mut parameters = vec![];
    let (mut depth, mut start) = (0i64, open + 1);
    for i in open + 1..close {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' if i + 1 < close => depth -= 1,
            _ => {}
        }
        if (t[i] == ',' && depth == 0) || i + 1 == close {
            let one = &t[start..i];
            let named = re(r"\(\s*\*\s*([A-Za-z_]\w*)\s*\)").search(one, 0).or_else(|| re(r"([A-Za-z_]\w*)\s*\Z").search(one, 0))?;
            parameters.push((text(one).trim().to_string(), text(&one[named[2]?..named[3]?])));
            start = i + 1;
        }
    }
    Some((parameters, text(&t[brace + 1..past(t, brace)? - 1])))
}

/// A lookup taken apart: `T value; if (TEST) { FOUND } else value = 0;`, then `return RESULT;` or what follows it.
struct Lookup {
    declared: String,
    value: String,
    test: String,
    found: String,
    rest: String,
}

fn lookup(body: &str) -> Option<Lookup> {
    let t = cs(body);
    let head = re(r"\A\s*([A-Za-z_]\w*(?: [A-Za-z_]\w*)?[ *]+)([A-Za-z_]\w*);\s*if\s*\(").search(&t, 0)?;
    let (declared, value) = (text(&t[head[2]?..head[3]?]), text(&t[head[4]?..head[5]?]));
    let open = head[1]? - 1;
    let close = past(&t, open)?;
    let test = text(&t[open + 1..close - 1]).trim().to_string();
    let arm = blanks(&t, close);
    if t.get(arm) != Some(&'{') || re(r"\A[A-Za-z_]\w*(?:->[A-Za-z_]\w*)+\Z").search(&cs(&test), 0).is_none() {
        return None;
    }
    let found_end = past(&t, arm)?;
    let other = blanks(&t, found_end);
    if !word_at(&t, other, "else") {
        return None;
    }
    let other_end = statement(&t, other + 4)?;
    re(&format!(r"\A[\s{{]*{value}\s*=\s*0;[\s}}]*\Z")).search(&t[other + 4..other_end], 0)?;
    let found = text(&t[arm + 1..found_end - 1]);
    if re(r"\b(?:return|goto|break|continue)\b").search(&cs(&found), 0).is_some() {
        return None;
    }
    Some(Lookup { declared, value, test, found, rest: text(&t[other_end..]) })
}

/// The setter's lookup and what it does with the object: the object's declaration and name, the expression that makes it
/// from the lookup's value, and the statements after.
fn setter(t: &[char], body: &str, object: &str, before: usize) -> Option<(Lookup, Option<(String, String, String)>, String)> {
    let b = cs(body);
    let Some(call) = re(r"\A\s*([A-Za-z_]\w*(?: [A-Za-z_]\w*)?[ *]+)([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\(\s*([A-Za-z_]\w*)\s*\);").search(&b, 0) else {
        let mut own = lookup(body)?;
        let rest = std::mem::take(&mut own.rest);
        return own.test.starts_with(&format!("{object}->")).then_some((own, None, rest));
    };
    let part = |k: usize| Some(text(&b[call[2 * k]?..call[2 * k + 1]?]));
    if part(4)? != object {
        return None;
    }
    let (parameters, inner) = helper(t, &part(3)?, before)?;
    let [(_, parameter)] = &parameters[..] else { return None };
    let mut found = lookup(&inner)?;
    let result = {
        let r = cs(&found.rest);
        let m = re(r"\A\s*return\s+([^;{}]+);\s*\Z").search(&r, 0)?;
        text(&r[m[2]?..m[3]?])
    };
    if !found.test.starts_with(&format!("{parameter}->")) {
        return None;
    }
    found.test = rename(&found.test, parameter, object);
    found.found = rename(&found.found, parameter, object);
    Some((found, Some((part(1)?, part(2)?, result)), text(&b[call[1]?..])))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = blank(&part.clean);
    let clean = &clean;
    let start = clean[..part.opening].iter().rposition(|&c| c == '}' || c == ';').map_or(0, |i| i + 1);
    let mut calls: Vec<(String, String, Vec<(usize, usize, String)>)> = vec![];
    for m in finditer(&re(r"(?<=[;{}\s])([A-Za-z_]\w*)\(([A-Za-z_]\w*),\s*([^;{}(),]+)\);"), clean, part.opening + 1, part.end) {
        let (f, o, v) = (text(group(clean, &m, 1)), text(group(clean, &m, 2)), text(group(clean, &m, 3)));
        let site = (m[0].unwrap(), m[1].unwrap(), v);
        match calls.iter_mut().find(|c| c.0 == f && c.1 == o) {
            Some(c) => c.2.push(site),
            None => calls.push((f, o, vec![site])),
        }
    }
    let mut out = vec![];
    for (function, object, mut sites) in calls {
        if !SITES.contains(&sites.len()) || text(&clean[part.opening..part.end]).contains(PREFIX) {
            continue;
        }
        let Some((parameters, body)) = helper(clean, &function, start) else { continue };
        let [(_, own), (value_type, value)] = &parameters[..] else { continue };
        let Some((found, made, rest)) = setter(clean, &body, own, start) else { continue };
        // most arms go on at one place; one that doesn't keeps its own copy
        let onwards: Vec<Option<usize>> = sites.iter().map(|s| onward(clean, s.1, part.opening + 1)).collect();
        let common = onwards.iter().max_by_key(|o| onwards.iter().filter(|p| p == o).count()).copied().flatten();
        let mut k = 0;
        sites.retain(|_| {
            k += 1;
            onwards[k - 1].is_some() && onwards[k - 1] == common
        });
        if !SITES.contains(&sites.len()) || re(r"\b(?:return|goto)\b").search(&cs(&rest), 0).is_some() {
            continue;
        }
        let lookup_value = format!("{PREFIX}value");
        let handle = format!("{PREFIX}handle");
        let stated = format!("{PREFIX}state");
        let place = |t: &str| {
            let t = rename(t, &found.value, &lookup_value);
            rename(&rename(&t, value, &stated), own, &object)
        };
        let test = rename(&found.test, own, &object);
        let inside = place(&found.found).replace(&test, &handle);
        let (after, made_type) = match &made {
            Some((declared, result, expression)) => {
                let object_value = format!("{PREFIX}object");
                let rest = rename(&rename(&rename(&rest, result, &object_value), value, &stated), own, &object);
                (format!("{object_value} = {};{rest}", place(expression)), format!("    {declared}{object_value};\n"))
            }
            None => (place(&rest), String::new()),
        };
        let word = re(r"\b(?:u32|unsigned int|unsigned long)\s+([A-Za-z_]\w*)\s*[;=]").search(&cs(&inside), 0).and_then(|m| Some(text(&cs(&inside)[m[2]?..m[3]?])));
        let ending = re(r"typedef const volatile \w+ ([A-Za-z_]\w*);").search(clean, 0).filter(|m| m[1].unwrap() < start).map(|m| text(&clean[m[2].unwrap()..m[3].unwrap()]));
        let declare = format!(
            "\n    {};\n    __typeof__({test}) {handle};\n    {}{lookup_value};\n{made_type}",
            rename(value_type, value, &stated),
            found.declared
        );
        let declare = declare.trim_end_matches('\n').to_string();
        for (dead_call, dead_test) in [(true, true), (true, false), (false, true), (false, false)] {
            if dead_call && word.is_none() {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, cs(&declare))];
            let call = if dead_call {
                if ending.is_none() {
                    edits.insert(0, (start, start, cs("\n\ntypedef unsigned int SharedDeadFn(void);\ntypedef const volatile SharedDeadFn SharedDeadEnd;")));
                }
                format!(" if ((unsigned short){} & 0x20000) (({} *)0)();", word.as_ref().unwrap(), ending.as_deref().unwrap_or("SharedDeadEnd"))
            } else {
                String::new()
            };
            let guard = if dead_test { format!(" if ((unsigned short)(unsigned int){lookup_value} & 0x10000) {lookup_value} = 0;") } else { String::new() };
            for (k, (from, to, given)) in sites.iter().enumerate() {
                let set = format!("{stated} = {given};");
                let text = if k == 0 {
                    format!("{set} {PREFIX}first: {handle} = {test}; if ({handle}) goto {PREFIX}found; else goto {PREFIX}none;")
                } else if k + 1 < sites.len() {
                    format!("{set} goto {PREFIX}first;")
                } else {
                    format!(
                        "{set} {handle} = {test}; if ({handle}) {{ {PREFIX}found: ; {{{inside}{call} }} }} else {{ {PREFIX}none: {lookup_value} = 0; }}{guard} {}",
                        after.trim_end()
                    )
                };
                // (the call may be an arm with no braces)
                let bare = !clean[..*from].iter().rfind(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, ';' | '{' | '}'));
                edits.push((*from, *to, cs(&if bare { format!("{{ {text} }}") } else { text })));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_sites_shared_by_goto.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPERS: &str = "extern u32 gBase;\nstatic inline Obj *find(Obj *o) {\n    u32 p;\n    if (o->link) {\n        u32 *ref = &gBase; u32 base;\n        p = (u32)o->link;\n        base = *ref;\n        p += base;\n    } else\n        p = 0;\n    return (Obj *)p;\n}\nstatic inline void set(Obj *o, void (*state)(Obj *)) {\n    Obj *p = find(o);\n    if (p != 0) {\n        p->on = 1;\n    }\n    o->cb = state;\n}\n";

    fn run(body: &str) -> Vec<String> {
        variants(&cs(&format!("{HELPERS}{body}")), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn arms_that_end_in_one_setter_share_its_copy() {
        let out = run("s32 f(Obj *x) {\n    s32 r = 0;\n    if (a) {\n        r = 1;\n        set(x, one);\n    } else if (b) {\n        set(x, two);\n    } else if (c)\n        set(x, three);\n    return r;\n}\n");
        assert_eq!(out.len(), 4);
        for want in [
            "typedef const volatile SharedDeadFn SharedDeadEnd;",
            "    void (*shared_state)(Obj *);\n    __typeof__(x->link) shared_handle;\n    u32 shared_value;\n    Obj *shared_object;\n",
            "r = 1;\n        shared_state = one; shared_first: shared_handle = x->link; if (shared_handle) goto shared_found; else goto shared_none;\n    }",
            "{\n        shared_state = two; goto shared_first;\n    }",
            "else if (c)\n        { shared_state = three; shared_handle = x->link; if (shared_handle) { shared_found: ;",
            "shared_value = (u32)shared_handle;",
            "if ((unsigned short)base & 0x20000) ((SharedDeadEnd *)0)(); } } else { shared_none: shared_value = 0; }",
            "shared_object = (Obj *)shared_value;\n    if (shared_object != 0) {\n        shared_object->on = 1;\n    }\n    x->cb = shared_state; }\n    return r;",
        ] {
            assert!(out[0].contains(want), "{want}\n{}", out[0]);
        }
        assert!(!out[3].contains("SharedDead") && !out[3].contains("0x10000"));
    }

    #[test]
    fn sites_that_go_on_elsewhere_are_left_alone() {
        // code behind one of three calls; a loop around the last
        assert!(run("void f(Obj *x) {\n    if (a) {\n        set(x, one);\n        g();\n    } else if (b) {\n        set(x, two);\n    } else {\n        set(x, three);\n    }\n}\n").is_empty());
        assert!(run("void f(Obj *x) {\n    if (a) {\n        set(x, one);\n    } else if (b) {\n        set(x, two);\n    } else {\n        while (c) {\n            set(x, three);\n        }\n    }\n}\n").is_empty());
        assert!(run("void f(Obj *x) {\n    if (a) {\n        set(x, one);\n    } else {\n        set(x, two);\n    }\n}\n").is_empty());
    }
}
