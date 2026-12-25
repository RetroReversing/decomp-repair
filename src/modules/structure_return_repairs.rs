//! structure_return_repairs.py: a `void f(Rec *out, ...)` ending in `*out = value;` written as `Rec f(...)` returning `value`.
//!
//! Also m2c's draft of a function that returns a small record of one element type (GCC's hidden result pointer shown as
//! the first parameter): `f32 *f(f32 *out, ...)` with `f32 sp10[2]; ... *(Rec *) out = *(Rec *) sp10; return out;` and
//! `g(out, ...); return out;` where it forwards another such function's result. The function then returns the record:
//! the first parameter goes, the arrays become records read by member, `g(sp18, ...);` becomes `sp18 = g(...);`,
//! `g(out, ...); return out;` becomes `return g(...);` and the callees' prototypes follow. Only all of it together
//! matches (KMC GCC 2.7.2 -O2 -g, a two-float record: 80 -> 0, the arrays kept with casts 3519): the target copies the
//! result and only then moves the pointer into `$v0`, the struct-return epilogue.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, Edit, IDENT};
use super::{cs, escape};

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='')`: one `structure_return` child, or none.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut out = void_form(source, name, header);
    if out.is_empty() {
        if let Some(text) = out_pointer_form(source, name, header) {
            out.push(("structure_return".to_string(), text));
        }
    }
    out
}

/// The members of a record's body when each is one plain `elem` (`f32 x; f32 y;`, `f32 x, y;`), in order.
fn members_of(body: &[char], elem: &[char]) -> Option<Vec<Text>> {
    let line = re(&format!(r"\s*{}\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*\Z", esc(elem)));
    let name = re(IDENT);
    let mut names = vec![];
    for piece in body.split(|c| *c == ';') {
        if strip(piece).is_empty() {
            continue;
        }
        let m = line.match_at(piece, 0)?;
        let list = group(piece, &m, 1);
        for n in name.find_all(list) {
            names.push(group(list, &n, 0).to_vec());
        }
    }
    Some(names)
}

/// m2c's out-pointer draft of a record-returning function (the module's second paragraph), or `None`.
fn out_pointer_form(source: &[char], name: &[char], header: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}').filter(|e| *e != 0).unwrap_or(part.end);
    let clean = &part.clean;
    let b0 = part.opening + 1;
    let body = slice(clean, b0, end.saturating_sub(1));
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(body, 0).is_some() {
        return None;
    }
    let (start, _) = find(source, name)?;
    let n = esc(name);
    let head = slice(clean, start, part.opening);
    let sig = re(&format!(r"\s*({IDENT})\s*\*\s*{n}\s*\(\s*({IDENT})\s*\*\s*({IDENT})\s*,([^()]*)\)\s*\Z")).match_at(head, 0)?;
    let (elem, output, args) = (group(head, &sig, 1), group(head, &sig, 3), group(head, &sig, 4));
    if elem != group(head, &sig, 2) {
        return None;
    }
    let (t, o) = (esc(elem), esc(output));
    let before = slice(clean, 0, start);
    let context = blank(&cat(&[header, &['\n'], slice(source, 0, start)]));
    let call = re(&format!(r"\b{n}\b"));
    if call.search(&context, 0).is_some() || call.search(body, 0).is_some() {
        return None;
    }
    let count_of = |pattern: &str, text: &[char]| re(pattern).find_all(text).len();
    // `*(Rec *) out = *(Rec *) local; return out;`: the record's name and the local that holds the result.
    let copy = re(&format!(r"\*\s*\(\s*({IDENT})\s*\*\s*\)\s*{o}\s*=\s*\*\s*\(\s*({IDENT})\s*\*\s*\)\s*({IDENT})\s*;\s*return\s+{o}\s*;"));
    let copies = finditer(&copy, body, 0, body.len());
    let record = group(body, copies.first()?, 1).to_vec();
    let r = esc(&record);
    let def = re(&format!(r"\btypedef\s+struct\s*(?:{IDENT}\s*)?{{([^{{}}]+)}}\s*{r}\s*;")).search(&context, 0)?;
    let members = members_of(group(&context, &def, 1), elem)?;
    if members.len() < 2 || re_m(&format!(r"^\s*#\s*define\s+(?:{r}|{o})\b")).search(&cat(&[header, &['\n'], source]), 0).is_some() {
        return None;
    }
    // The function's arrays of that many elements: the locals that can be the record.
    let declared = re_m(&format!(r"^[ \t]*({t}\s+({IDENT})\s*\[\s*(\d+)\s*\]\s*;)"));
    let mut arrays: Vec<(Text, (usize, usize))> = vec![];
    for d in finditer(&declared, body, 0, body.len()) {
        if group(body, &d, 3).iter().collect::<String>().parse::<usize>().ok() == Some(members.len()) {
            arrays.push((group(body, &d, 2).to_vec(), span(&d, 1)));
        }
    }
    let is_array = |x: &[char]| arrays.iter().any(|(a, _)| a.as_slice() == x);
    let mut edits: Vec<Edit> = vec![];
    let mut callees: Vec<Text> = vec![];
    let mut used: Vec<Text> = vec![];
    let mut calls: Vec<(Text, Text)> = vec![];
    for c in &copies {
        let local = group(body, c, 3);
        if group(body, c, 1) != record.as_slice() || group(body, c, 2) != record.as_slice() || !is_array(local) {
            return None;
        }
        used.push(local.to_vec());
        calls.push((vec![], local.to_vec()));
        let (a, b) = span(c, 0);
        edits.push((b0 + a, b0 + b, cat(&[&cs("return "), local, &[';']])));
    }
    // `g(out, ...); return out;`: another such function's result handed on.
    let forward = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT})\s*\(\s*{o}\s*,\s*([^;{{}}]*?)\)\s*;\s*return\s+{o}\s*;"));
    let forwards = finditer(&forward, body, 0, body.len());
    for f in &forwards {
        let (callee, (a, _), (_, b)) = (group(body, f, 2), span(f, 2), span(f, 0));
        let (x, y) = span(f, 3);
        callees.push(callee.to_vec());
        calls.push((callee.to_vec(), vec![]));
        edits.push((b0 + a, b0 + b, cat(&[&cs("return "), callee, &['('], slice(source, b0 + x, b0 + y), &cs(");")])));
    }
    // `g(local, ...);`: a result taken into one of the arrays.
    let fill = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT})\s*\(\s*({IDENT})\s*,\s*([^;{{}}]*?)\)\s*;"));
    for f in finditer(&fill, body, 0, body.len()) {
        let (callee, local) = (group(body, &f, 2), group(body, &f, 3));
        if !is_array(local) {
            continue;
        }
        let ((a, _), (_, b), (x, y)) = (span(&f, 2), span(&f, 0), span(&f, 4));
        callees.push(callee.to_vec());
        used.push(local.to_vec());
        calls.push((callee.to_vec(), local.to_vec()));
        edits.push((b0 + a, b0 + b, cat(&[local, &cs(" = "), callee, &['('], slice(source, b0 + x, b0 + y), &cs(");")])));
    }
    // Nothing else may name the result pointer or return: every way out hands a record on.
    let leaves = copies.len() + forwards.len();
    if count_of(&format!(r"\b{o}\b"), body) != 2 * leaves || count_of(r"\breturn\b", body) != leaves {
        return None;
    }
    callees.sort();
    callees.dedup();
    used.sort();
    used.dedup();
    // Each callee: a prototype of the file that takes the element pointer first, and no other use in the function.
    for callee in &callees {
        let g = esc(callee);
        if re(r"\A(?:if|while|for|switch|return|sizeof|do|else)\Z").match_at(callee, 0).is_some() {
            return None;
        }
        let proto = re_m(&format!(r"^[ \t]*(?:extern\s+)?{IDENT}\s*\**\s*\b{g}\s*\(\s*{t}\s*\*\s*(?:{IDENT}\s*)?,\s*([^()]*)\)\s*;"));
        let found = finditer(&proto, before, 0, before.len());
        if found.len() != 1 || count_of(&format!(r"\b{g}\b"), &context) != 1 {
            return None;
        }
        if count_of(&format!(r"\b{g}\b"), body) != calls.iter().filter(|(c, _)| c == callee).count() {
            return None;
        }
        let ((a, b), (x, y)) = (span(&found[0], 0), span(&found[0], 1));
        edits.push((a, b, cat(&[&record, &[' '], callee, &['('], slice(source, x, y), &cs(");")])));
    }
    // Each array used so: only its elements by number besides, which become the record's members.
    for local in &used {
        let l = esc(local);
        let element = re(&format!(r"(?<![&\w.>]){l}\s*\[\s*(\d+)\s*\]"));
        let (_, (d0, d1)) = arrays.iter().find(|(x, _)| x == local)?;
        let elements: Vec<_> = finditer(&element, body, 0, body.len()).into_iter().filter(|e| e[0].unwrap() < *d0 || e[0].unwrap() >= *d1).collect();
        let whole = calls.iter().filter(|(_, x)| x == local).count();
        if count_of(&format!(r"\b{l}\b"), body) != elements.len() + whole + 1 {
            return None;
        }
        for e in &elements {
            let index = group(body, e, 1).iter().collect::<String>().parse::<usize>().ok()?;
            let member = members.get(index)?;
            let (a, b) = span(e, 0);
            edits.push((b0 + a, b0 + b, cat(&[local, &['.'], member])));
        }
        edits.push((b0 + d0, b0 + d1, cat(&[&record, &[' '], local, &[';']])));
    }
    edits.push((start, part.opening, cat(&[&record, &[' '], name, &['('], strip(args), &cs(") ")])));
    Some(edit(source, &edits))
}

fn void_form(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(mut part) = view(source, name) else { return vec![] };
    if let Some(e) = close(&part.clean, part.opening, '{', '}') {
        if e != 0 {
            part.end = e;
        }
    }
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&body, 0).is_some() {
        return vec![];
    }
    let Some((start, _)) = find(source, name) else { return vec![] };
    let n = esc(name);
    let head = slice(&part.clean, start, part.opening);
    let Some(sig) = re(&format!(r"\s*void\s+{n}\s*\(\s*({IDENT})\s*\*\s*({IDENT})\s*,([^()]*)\)\s*\Z")).match_at(head, 0) else {
        return vec![];
    };
    let (record, output, args) = (group(head, &sig, 1), group(head, &sig, 2), group(head, &sig, 3));
    let context = blank(&cat(&[header, &['\n'], slice(source, 0, start)]));
    let (r, o) = (esc(record), esc(output));
    if re(&format!(r"\btypedef\s+struct\s*(?:{IDENT}\s*)?{{[^{{}}]+}}\s*{r}\s*;")).search(&context, 0).is_none() {
        return vec![];
    }
    let call = re(&format!(r"\b{n}\s*\("));
    if call.search(&context, 0).is_some() || call.search(&body, 0).is_some() {
        return vec![];
    }
    let all = cat(&[header, &['\n'], source]);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{r}|{o})\b")).search(&all, 0).is_some() {
        return vec![];
    }
    let Some(tail) = re(&format!(r"\*\s*{o}\s*=\s*({IDENT})\s*;\s*$")).search(&body, 0) else { return vec![] };
    if re(&format!(r"\b{o}\b")).find_all(&body).len() != 1 {
        return vec![];
    }
    let value = group(&body, &tail, 1).to_vec();
    if re(&format!(r"\b{r}\s+{}\s*;", esc(&value))).search(&body, 0).is_none() {
        return vec![];
    }
    let (t0, t1) = span(&tail, 0);
    if re(r"\breturn\b").search(slice(&body, 0, t0), 0).is_some() {
        return vec![];
    }
    let sig_text = cat(&[record, &[' '], name, &['('], strip(args), &[')', '\n']]);
    let ret = cat(&[&"return ".chars().collect::<Vec<_>>(), &value, &[';', '\n']]);
    let edits = vec![(start, part.opening, sig_text), (part.opening + 1 + t0, part.opening + 1 + t1, ret)];
    vec![("structure_return".to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "structure_return_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef struct Pair { f32 x; f32 y; } Pair;\n";
    const SOURCE: &str = "M2C_UNK g(f32 *, void *, s32);\nM2C_UNK h(f32 *, void *, s32);\n\nf32 *f(f32 *arg0, void *arg1, f32 arg2, s32 arg3) {\n    f32 sp10[2];\n    f32 sp18[2];\n    f32 sp20[2];\n\n    if (arg2 <= 0.0f) {\n        g(arg0, arg1, arg3);\n        return arg0;\n    }\n    h(sp18, arg1, arg3);\n    sp18[0] *= arg2;\n    sp18[1] *= arg2;\n    g(sp20, arg1, arg3);\n    sp10[0] = sp20[0] + sp18[0];\n    sp10[1] = sp20[1] + sp18[1];\n    *(Pair *) arg0 = *(Pair *) sp10;\n    return arg0;\n}\n";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(HEADER)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn out_pointer_draft_returns_the_record() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 1, "{out:?}");
        let out = &out[0];
        assert!(out.contains("Pair g(void *, s32);\nPair h(void *, s32);"), "{out}");
        assert!(out.contains("Pair f(void *arg1, f32 arg2, s32 arg3) {\n    Pair sp10;\n    Pair sp18;\n    Pair sp20;"), "{out}");
        assert!(out.contains("        return g(arg1, arg3);\n    }\n    sp18 = h(arg1, arg3);\n    sp18.x *= arg2;\n    sp18.y *= arg2;\n    sp20 = g(arg1, arg3);"), "{out}");
        assert!(out.contains("    sp10.x = sp20.x + sp18.x;\n    sp10.y = sp20.y + sp18.y;\n    return sp10;\n}"), "{out}");
        assert!(!out.contains("arg0"), "{out}");
    }

    #[test]
    fn out_pointer_draft_left_alone_when_the_pointer_or_an_array_is_used_another_way() {
        assert!(run(&SOURCE.replace("    sp18[0] *= arg2;", "    arg0[0] = 0.0f;\n    sp18[0] *= arg2;")).is_empty());
        assert!(run(&SOURCE.replace("    sp18[0] *= arg2;", "    use(sp18, 1);\n    sp18[0] *= arg2;")).is_empty());
        assert!(run(&SOURCE.replace("    sp18[0] *= arg2;", "    use(&sp20[1]);\n    sp18[0] *= arg2;")).is_empty());
        assert!(run(&SOURCE.replace("M2C_UNK h(f32 *, void *, s32);\n", "")).is_empty());
        assert!(run(&SOURCE.replace("f32 sp20[2];", "f32 sp20[3];")).is_empty());
    }
}
