//! callee_arity_trim.py: trailing call arguments a callee's matched definition does not take, dropped. Also the
//! leading `float` locals m2c passes from registers an earlier computation left (`$f12`, `$f14`) to a matched callee
//! whose first parameter is no float, which O32 passes in integer registers: those are dropped, and the local
//! prototype becomes the definition's parameter list (an N64 terrain query, IDO 7.1: 1806 -> 1366).
//! And the leading arguments of any call with more arguments than the definition takes, when they are plain names or
//! literals: m2c passes what an argument register still held (the function's own first parameter in `$a0`) ahead of the
//! real arguments, `g(a, p->x, q)` for `g(x, q)`. The prototype loses its leading parameters in the same child. A
//! 155-instruction name-entry handler (SN GCC 2.8.1 -O2), two such callees: 375 -> 165.
//! Public: [`variants`]`(source, name, callees)` (`callees` defaults to the empty text). Complete for every argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{finditer, group, re, re_m, slice, splice, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "callee_arity_trim";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_arguments(text)`: `(start, end)` of each top-level argument inside a call's parentheses.
pub fn arguments(text: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (index, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            out.push((start, index));
            start = index + 1;
        }
    }
    if !strip(text).is_empty() {
        out.push((start, text.len()));
    }
    out
}

/// `_params(text)`.
fn params(text: &[char]) -> Vec<Text> {
    let text = strip(text);
    if text.is_empty() || text == cs("void").as_slice() {
        return vec![];
    }
    split_args(text).into_iter().map(|(a, b)| strip(&text[a..b]).to_vec()).collect()
}

/// `_definition(callees, callee)`: the parameter list of the callee's one matched definition, or `None`.
fn definition(callees: &[char], callee: &[char]) -> Option<Vec<Text>> {
    let clean = blank(callees);
    let hits = finditer(&re(&format!(r"(?<![\w.>]){}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*{{", e(callee))), &clean, 0, clean.len());
    if hits.len() == 1 {
        Some(params(group(&clean, &hits[0], 1)))
    } else {
        None
    }
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort();
    ordered.reverse();
    splice(source.to_vec(), &ordered)
}

fn prototypes(clean: &[char], span: (usize, usize), callee: &[char], count: usize) -> Vec<Edit> {
    prototypes_kept(clean, span, callee, count, false)
}

/// The edits that leave `count` parameters in every local prototype of `callee`: its first ones, or with `last` its last.
fn prototypes_kept(clean: &[char], span: (usize, usize), callee: &[char], count: usize, last: bool) -> Vec<Edit> {
    let mut edits = vec![];
    let pat = re_m(&format!(r"^[^\n;{{}}#]*?(?<![\w.>]){}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*;", e(callee)));
    for hit in finditer(&pat, clean, 0, clean.len()) {
        if span.0 <= hit[0].unwrap() && hit[0].unwrap() < span.1 {
            continue;
        }
        let inner = group(clean, &hit, 1);
        let ps = arguments(inner);
        let s = strip(inner);
        if s.is_empty() || s == cs("void").as_slice() || ps.len() <= count || super::pattern_repairs::contains(inner, "...") {
            continue;
        }
        let text = if count == 0 {
            cs("void")
        } else if last {
            strip(slice(inner, ps[ps.len() - count].0, inner.len())).to_vec()
        } else {
            slice(inner, 0, ps[count - 1].1).to_vec()
        };
        edits.push((hit[2].unwrap(), hit[3].unwrap(), text));
    }
    edits
}

/// The definition's return type, when it is a word before its name (`void rotate(`).
fn definition_returns_void(callees: &[char], callee: &[char]) -> bool {
    let clean = blank(callees);
    re(&format!(r"(?<![\w.>*])void\s+{}\s*\(", e(callee))).search(&clean, 0).is_some()
}

/// One child per callee whose extra arguments are float locals before a first parameter that is not a float.
fn leading_floats(clean: &[char], span: (usize, usize), opening: usize, callees: &[char]) -> Vec<(Text, Vec<Edit>)> {
    let region = slice(clean, span.0, span.1);
    let float_local = |name: &[char]| {
        re_m(&format!(r"^[ \t]*(?:f32|float|f64|double)[ \t]+{}[ \t]*;", e(name))).search(region, 0).is_some()
    };
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let mut per: Vec<(Text, Vec<Edit>)> = vec![];
    for hit in finditer(&call, clean, 0, span.1) {
        let callee = group(clean, &hit, 1);
        if hit[0].unwrap() < opening {
            continue;
        }
        let Some(ps) = definition(callees, callee) else { continue };
        let Some(first) = ps.first() else { continue };
        if re(r"(?<![\w])(?:f32|float|f64|double)(?![\w \t]*\*)").search(first, 0).is_some() {
            continue;
        }
        let hend = hit[1].unwrap();
        let Some(close) = super::pattern_repairs::close_paren(clean, hend - 1) else { continue };
        let inner = slice(clean, hend, close - 1);
        let args = arguments(inner);
        if args.len() <= ps.len() {
            continue;
        }
        let extra = args.len() - ps.len();
        if !args[..extra].iter().all(|&(a, b)| float_local(strip(&inner[a..b]))) {
            continue;
        }
        let start = hend + args[extra].0;
        let lead = inner[args[extra].0..].iter().take_while(|c| c.is_whitespace()).count();
        if !per.iter().any(|(k, _)| k == callee) {
            let mut edits = vec![];
            let prototype = re_m(&format!(r"^([^\n;{{}}#]*?)(?<![\w.>]){}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*;", e(callee)));
            for found in finditer(&prototype, clean, 0, opening) {
                let list: Vec<String> = ps.iter().map(|p| p.iter().collect()).collect();
                edits.push((found[4].unwrap(), found[5].unwrap(), cs(&list.join(", "))));
                let ret: Text = group(clean, &found, 1).to_vec();
                let ret = strip(&ret);
                if definition_returns_void(callees, callee) && ret != cs("void").as_slice() {
                    edits.push((found[2].unwrap(), found[3].unwrap(), cs("void ")));
                }
            }
            per.push((callee.to_vec(), edits));
        }
        per.iter_mut().find(|(k, _)| k == callee).unwrap().1.push((hend, start + lead, vec![]));
    }
    per
}

/// Whether evaluating these arguments does more than make a value: a call, a step or an assignment. Dropping any other
/// argument (`p->x`, `&D_1`, `(u8) v & 0xFF`) leaves the program as it was.
fn does_something(t: &[char]) -> bool {
    let text: String = t.iter().collect();
    let text = text.replace("==", "  ").replace("!=", "  ").replace("<=", "  ").replace(">=", "  ");
    let text: Text = text.replace("<<=", "=").replace(">>=", "=").chars().collect();
    re(r"\+\+|--|=|(?<![\w.>])(?!(?:M2C_FIELD|sizeof)\b)[A-Za-z_]\w*\s*\(|\(\s*\*[^()]*\)\s*\(|\]\s*\(").search(&text, 0).is_some()
}

/// A callee declared without parameters and called here with two argument counts: the longer calls cut to the
/// shortest, the registers m2c read into one call that another shows the callee never takes
/// (`sin(a + 0x4000, v, limit) * k + sin(a)`). One child per callee.
fn own_calls(source: &[char], clean: &[char], span: (usize, usize)) -> Vec<(String, Text)> {
    let Some(open) = (span.0..span.1).find(|&i| clean[i] == '{') else { return vec![] };
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    // Each callee's calls: (just past `(`, the `)`, the arguments).
    let mut calls: Vec<(Text, Vec<(usize, usize, Vec<(usize, usize)>)>)> = vec![];
    for hit in finditer(&call, clean, open, span.1) {
        let callee = group(clean, &hit, 1);
        if ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| callee == cs(k).as_slice()) {
            continue;
        }
        let hend = hit[1].unwrap();
        let Some(close) = super::pattern_repairs::close_paren(clean, hend - 1) else { continue };
        let found = (hend, close - 1, arguments(slice(clean, hend, close - 1)));
        match calls.iter_mut().find(|(k, _)| k == callee) {
            Some((_, list)) => list.push(found),
            None => calls.push((callee.to_vec(), vec![found])),
        }
    }
    let mut out = vec![];
    for (callee, list) in calls {
        let least = list.iter().map(|c| c.2.len()).min().unwrap_or(0);
        if least == 0 || list.iter().all(|c| c.2.len() == least) {
            continue;
        }
        let empty = re_m(&format!(r"(?<![\w.>]){}\s*\(\s*\)\s*;", e(&callee)));
        if empty.search(slice(clean, 0, span.0), 0).is_none() {
            continue;
        }
        // Only arguments that are plain names or literals are dropped: a call among them would be lost with it.
        let mut edits = vec![];
        for (start, end, args) in &list {
            if args.len() == least {
                continue;
            }
            let from = start + args[least - 1].1;
            // a format string says the callee reads them: it takes what it is told to
            if source[*start..*end].contains(&'"') || does_something(&clean[from..*end]) {
                edits.clear();
                break;
            }
            edits.push((from, *end, vec![]));
        }
        if !edits.is_empty() {
            out.push((FAMILY.to_string(), apply(source, &edits)));
        }
    }
    out.truncate(LIMIT);
    out
}

/// `variants(source, name, callees='')`.
pub fn variants(source: &[char], name: &[char], callees: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let own = own_calls(source, &clean, span);
    if callees.is_empty() {
        return own;
    }
    let head = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", e(name))).search(slice(&clean, span.0, span.1), 0);
    let Some(head) = head else { return vec![] };
    let opening = span.0 + head[1].unwrap() - 1;
    let mut per: Vec<(Text, Vec<Edit>)> = vec![];
    let mut front: Vec<(Text, Vec<Edit>)> = vec![];
    let float_local = |name: &[char]| {
        re_m(&format!(r"^[ \t]*(?:f32|float|f64|double)[ \t]+{}[ \t]*;", e(name))).search(slice(&clean, span.0, span.1), 0).is_some()
    };
    let floats = leading_floats(&clean, span, opening, callees);
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let dropped_ok = re(&format!(r"(?:{IDENT}|-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\Z"));
    for hit in finditer(&call, &clean, 0, span.1) {
        let callee = group(&clean, &hit, 1);
        if hit[0].unwrap() < opening || ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| callee == cs(k).as_slice()) {
            continue;
        }
        let Some(ps) = definition(callees, callee) else { continue };
        let real = ps.iter().filter(|p| !strip(p).is_empty() && strip(p) != cs("void").as_slice()).count();
        let count = if real == 0 { 0 } else { ps.len() };
        let hend = hit[1].unwrap();
        let (mut depth, mut close) = (0i64, None);
        for index in hend - 1..span.1 {
            depth += (clean[index] == '(') as i64 - (clean[index] == ')') as i64;
            if depth == 0 {
                close = Some(index);
                break;
            }
        }
        let Some(close) = close else { continue };
        let inner = slice(&clean, hend, close);
        let args = arguments(inner);
        if args.len() <= count {
            continue;
        }
        // the extra arguments at the front: what an argument register still held, passed ahead of the real ones
        let extra = args.len() - count;
        // a float local ahead of a first parameter that is not a float is `leading_floats`' cut, not one from the end
        if floats.iter().any(|(k, _)| k == callee) && args[..extra].iter().all(|&(a, b)| float_local(strip(&inner[a..b]))) {
            continue;
        }
        // (float locals at the front are `leading_floats`' own case, which reads the first parameter's type)
        let plain = |&(a, b): &(usize, usize)| {
            let one = strip(&inner[a..b]);
            dropped_ok.match_at(one, 0).is_some() && !float_local(one)
        };
        if count > 0 && args[..extra].iter().all(plain) {
            if !front.iter().any(|(k, _)| k == callee) {
                front.push((callee.to_vec(), prototypes_kept(&clean, span, callee, count, true)));
            }
            let lead = inner[args[extra].0..].iter().take_while(|c| c.is_whitespace()).count();
            front.iter_mut().find(|(k, _)| k == callee).unwrap().1.push((hend, hend + args[extra].0 + lead, vec![]));
        }
        if !args[count..].iter().all(|&(a, b)| dropped_ok.match_at(strip(&inner[a..b]), 0).is_some()) {
            continue;
        }
        let cut = hend + if count > 0 { args[count - 1].1 } else { 0 };
        if !per.iter().any(|(k, _)| k == callee) {
            per.push((callee.to_vec(), prototypes(&clean, span, callee, count)));
        }
        per.iter_mut().find(|(k, _)| k == callee).unwrap().1.push((cut, close, vec![]));
    }
    let mut out: Vec<(String, Text)> = floats.iter().map(|(_, edits)| (FAMILY.to_string(), apply(source, edits))).collect();
    // every callee at once, each by its own cut: a float ahead is dropped from the front, the others from the end
    let mut every = floats.clone();
    every.extend(per.iter().filter(|(callee, _)| !floats.iter().any(|(k, _)| k == callee)).cloned());
    let all: Vec<Edit> = every.iter().flat_map(|(_, s)| s.iter().cloned()).collect();
    if every.len() > 1 && (!floats.is_empty() || per.len() > 1) {
        out.push((FAMILY.to_string(), apply(source, &all)));
    }
    for (_, sites) in &per {
        out.push((FAMILY.to_string(), apply(source, sites)));
    }
    let all: Vec<Edit> = front.iter().flat_map(|(_, s)| s.iter().cloned()).collect();
    if front.len() > 1 {
        out.push((FAMILY.to_string(), apply(source, &all)));
    }
    for (_, sites) in &front {
        out.push((FAMILY.to_string(), apply(source, sites)));
    }
    let mut seen: Vec<Text> = vec![];
    out.retain(|(_, child)| {
        let new = !seen.contains(child);
        if new {
            seen.push(child.clone());
        }
        new
    });
    out.truncate(LIMIT);
    out
}

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "callee_arity_trim",
    families: &["callee_arity_trim"],
    needs: &["source", "name", "callees", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_arity_trim.variants" => {
            let callees = a.get(2).map_or(vec![], |c| text(c));
            let asm = a.get(3).map_or(vec![], |c| text(c));
            let (source, name) = (text(a[0]), text(a[1]));
            let mut r = variants(&source, &name, &callees);
            // (a matched callee takes fewer parameters, and its caller may still have set the registers)
            r.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_the_stray_leading_arguments_and_their_prototype_parameters() {
        let source = cs("void put(void *, void *, void *);\nvoid cut(void *, void *, s32);\n\nvoid f(Rec *arg0) {\n    put(arg0, arg0->name, (u8 *) arg0 + 0x18);\n    cut(arg0, arg0->name, len(arg0->name) - 1);\n}\n");
        let callees = cs("void put(u8 *dst, u8 *src) {\n}\nvoid cut(u8 *text, s32 at) {\n}\n");
        let out: Vec<String> = variants(&source, &cs("f"), &callees).into_iter().map(|(_, t)| t.iter().collect()).collect();
        // both callees in the first child, then each alone
        assert!(out[0].contains("void put(void *, void *);\nvoid cut(void *, s32);"), "{out:?}");
        assert!(out[0].contains("    put(arg0->name, (u8 *) arg0 + 0x18);\n    cut(arg0->name, len(arg0->name) - 1);"), "{out:?}");
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[1].contains("put(arg0->name, ") && out[1].contains("cut(arg0, arg0->name, "), "{out:?}");
        // a leading argument that is an expression stays, and so does a call that has the definition's count
        let kept = cs("void put(void *, void *, void *);\n\nvoid f(Rec *arg0) {\n    put(arg0->next, arg0->name, (u8 *) arg0 + 0x18);\n    len(arg0);\n}\n");
        assert!(variants(&kept, &cs("f"), &cs("void put(u8 *dst, u8 *src) {\n}\ns32 len(u8 *text) {\n}\n")).is_empty());
    }

    #[test]
    fn drops_the_float_locals_before_an_integer_first_parameter() {
        let source = cs("s32 turn(f32, f32, s32, void *);\n\nvoid f(void *p) {\n    f32 a;\n    f32 b;\n\n    turn(a, b, 1, p);\n}\n");
        let callees = cs("void turn(s16 n, f32 *out) {\n}\n");
        let out = variants(&source, &cs("f"), &callees);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("void turn(s16 n, f32 *out);"), "{text}");
        assert!(text.contains("    turn(1, p);"), "{text}");
        // A float first parameter takes $f12: nothing is dropped from the front.
        let floats = variants(&source, &cs("f"), &cs("void turn(f32 n, f32 *out) {\n}\n"));
        assert!(floats.iter().all(|(_, child)| !child.iter().collect::<String>().contains("turn(1, p)")));
    }

    #[test]
    fn a_step_or_a_format_call_keeps_its_arguments() {
        let made = |call: &str| variants(&cs(&format!("s32 sin();\nvoid f(s32 a, s32 i) {{\n    sin(a);\n    {call};\n}}\n")), &cs("f"), &[]);
        assert_eq!(made("sin(a, i)").len(), 1);
        assert!(made("sin(a, i--)").is_empty());
        for dropped in ["&D_1, &D_2", "i & 0xFF", "M2C_FIELD(&D_1, s32 *, 4)", "(u8) i"] {
            assert_eq!(made(&format!("sin(a, {dropped})")).len(), 1, "{dropped}");
        }
        for kept in ["next()", "i += 1", "(*cb)(i)", "table[i](a)"] {
            assert!(made(&format!("sin(a, {kept})")).is_empty(), "{kept}");
        }
        assert!(made("sin(\"%d\", i)").is_empty());
    }

    #[test]
    fn every_callee_keeps_its_own_cut() {
        let callees = "void one(void) {}\nvoid two(Obj *o, s32 id) {}\n";
        let source = "s32 one(s32);\nvoid two(f64, void *, s32);\nvoid f(void) {\n    f64 temp_fa0;\n    s32 a;\n\n    one(a);\n    two(temp_fa0, D_1, 5);\n}\n";
        let made: Vec<String> = variants(&cs(source), &cs("f"), &cs(callees)).iter().map(|v| v.1.iter().collect()).collect();
        assert!(made.iter().any(|t| t.contains("    one();\n    two(D_1, 5);\n")), "{made:?}");
        assert!(!made.iter().any(|t| t.contains("two(temp_fa0, D_1)")), "{made:?}");
    }
}
