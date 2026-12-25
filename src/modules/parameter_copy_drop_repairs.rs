//! parameter_copy_drop_repairs.py: m2c's local copy of a parameter (`var = arg;`) written back as the parameter itself.
//! Complete for every argument (the Python never raises).
//!
//! m2c's draft of a function that keeps its parameters in the frame copies each through casts instead, `sp8 = (s32) arg2;
//! sp10 = (s32) (u16) arg4;`, with the stack parameters as words. `cast_copies` drops those too, and types a word parameter that is only
//! ever read through one narrow cast as that type: nine copies of a 146-instruction GBA map copy (agbcc -O2), 7195 -> 5767.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "parameter_copy_drop";
pub const TYPE: &str = r"(?:(?:unsigned|signed|const)\s+)*[A-Za-z_]\w*";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { rstrip(lstrip(t)) }

/// `_norm`.
pub fn norm(t: &[char]) -> Text {
    let s = sub(&re(r"\s+"), &cs(" "), t, 0);
    strip(&s).to_vec()
}

/// `_parameters`: name -> normalised type, a later duplicate replacing the earlier.
pub fn parameters(part: &View) -> Vec<(Text, Text)> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(r"\(([^()]*)\)\s*$").search(head, 0) else { return vec![] };
    let mut found: Vec<(Text, Text)> = vec![];
    let pat = cs(&format!(r"\s*({TYPE})((?:\s*\*)*)\s*\b({IDENT})\s*"));
    for piece in group(head, &sig, 1).split(|&c| c == ',') {
        if let Some(m) = fullmatch(&[&pat], 0, piece) {
            let stars = group(piece, &m, 2);
            let mut ty = norm(group(piece, &m, 1));
            if !stars.is_empty() { ty.push(' '); }
            let st: Text = stars.iter().copied().filter(|&c| c != ' ').collect();
            ty.extend_from_slice(strip(&st));
            let n = group(piece, &m, 3).to_vec();
            match found.iter_mut().find(|(k, _)| *k == n) { Some(e) => e.1 = ty, None => found.push((n, ty)) }
        }
    }
    found
}

fn lookup<'a>(p: &'a [(Text, Text)], n: &[char]) -> Option<&'a Text> { p.iter().find(|(k, _)| k == n).map(|(_, v)| v) }

/// `_assigned`.
fn assigned(body: &[char], local: &str, copy: (usize, usize)) -> bool {
    let write = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
    for hit in finditer(&re(&format!(r"(?<![\w.>])(?<!->){local}\b")), body, 0, body.len()) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if copy.0 <= s && s < copy.1 { continue; }
        let after = slice(body, e, e + 3);
        let before = slice(body, s.saturating_sub(2), s);
        if write.match_at(after, 0).is_some() || before == ['+', '+'] || before == ['-', '-'] { return true; }
    }
    false
}

/// `_jumps_back`.
fn jumps_back(body: &[char]) -> bool {
    let goto_re = re(&format!(r"\bgoto\b\s*({IDENT})?"));
    for hit in finditer(&goto_re, body, 0, body.len()) {
        let Some(ls) = hit[2] else { return true };
        let le = hit[3].unwrap();
        if ls == le { return true; }
        let label = g(&body[ls..le]);
        let after = &body[hit[1].unwrap()..];
        if re(&format!(r"(?:[;{{}}]|^)\s*{label}\s*:(?!:)")).search(after, 0).is_none() {
            return true;
        }
    }
    false
}

fn singles(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(body, 0).is_some() { return vec![]; }
    let jumps = jumps_back(body);
    let params = parameters(&part);
    if params.is_empty() { return vec![]; }
    let base = part.opening + 1;
    let mut result = vec![];
    let copy_re = re(&format!(r"(?:(?<=[;{{}}])|^)\s*({IDENT})\s*=\s*({IDENT})\s*;"));
    for copy in finditer(&copy_re, body, 0, body.len()) {
        let (local, param) = (group(body, &copy, 1), group(body, &copy, 2));
        let (cs_, ce) = (copy[0].unwrap(), copy[1].unwrap());
        let Some(ptype) = lookup(&params, param) else { continue };
        if lookup(&params, local).is_some() || local == param { continue; }
        let (l, p) = (g(local), g(param));
        let word = |n: &str| re(&format!(r"(?<![\w.>])(?<!->){n}\b"));
        // reads of the parameter before the copy see the value the copy takes; one after it would see the local's writes
        if word(&p).search(&body[ce..], 0).is_some() || (jumps && word(&p).search(&body[..cs_], 0).is_some()) { continue; }
        if re(&format!(r"(?&)\s*{l}\b")).search(body, 0).is_some() || (jumps && assigned(body, &l, (cs_, ce))) { continue; }
        let mut declaration: Option<Vec<Option<usize>>> = None;
        let decl_re = re(&format!(r"\b({TYPE})\s+([^;(){{}}=\[\]]*?)\s*;"));
        let stars_pat = cs(&format!(r"((?:\*\s*)*){}", g(&escape(local))));
        for decl in finditer(&decl_re, body, 0, body.len()) {
            let names: Vec<&[char]> = group(body, &decl, 2).split(|&c| c == ',').map(strip).collect();
            let stars = if names.len() == 1 { fullmatch(&[&stars_pat], 0, names[0]) } else { None };
            let dtype = norm(group(body, &decl, 1));
            let mut kind = dtype.clone();
            if let Some(s) = &stars {
                let st: Text = group(names[0], s, 1).iter().copied().filter(|&c| c != ' ').collect();
                if !st.is_empty() { kind.push(' '); kind.extend(st); }
            }
            let hit = (names.iter().any(|n| *n == local) && dtype == *ptype) || (stars.is_some() && kind == *ptype);
            if hit && decl[1].unwrap() <= cs_ { declaration = Some(decl); }
        }
        let Some(declaration) = declaration else { continue };
        let before_text = &body[..cs_];
        if before_text.iter().filter(|&&c| c == '{').count() != before_text.iter().filter(|&&c| c == '}').count() { continue; }
        let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
        let wr = word(&l);
        if finditer(&wr, before_text, 0, before_text.len()).iter().any(|m| !(ds <= m[0].unwrap() && m[0].unwrap() < de)) { continue; }
        let names: Vec<&[char]> = group(body, &declaration, 4 - 2).split(|&c| c == ',').map(strip).collect();
        let rest: Vec<String> = names.iter().filter(|n| **n != local && {
            let squeezed: Text = n.iter().copied().filter(|&c| !(crate::scan::py_isspace(c) || c == '*')).collect();
            squeezed != local
        }).map(|n| g(n)).collect();
        let mut edits: Vec<Edit> = vec![(base + cs_, base + ce, vec![])];
        let text = if rest.is_empty() { vec![] } else { cs(&format!("{} {};", g(group(body, &declaration, 1)), rest.join(", "))) };
        edits.push((base + ds, base + de, text));
        for u in finditer(&wr, body, 0, body.len()) {
            let us = u[0].unwrap();
            if (ds <= us && us < de) || (cs_ <= us && us < ce) { continue; }
            edits.push((base + us, base + u[1].unwrap(), param.to_vec()));
        }
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result.truncate(3);
    let _ = span;
    result
}

fn is_word(kind: &str) -> bool { matches!(kind, "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "M2C_UNK" | "M2C_UNK32") }
fn is_narrow(kind: &str) -> bool { matches!(kind, "u8" | "s8" | "u16" | "s16") }

/// One copy `local = (casts) param;` at the function's outer level folded into the parameter, when nothing else writes either.
fn cast_copy(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    let base = part.opening + 1;
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(body, 0).is_some() { return None; }
    let params = parameters(&part);
    let copy_re = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*((?:\([ \t]*(?:s32|u32|u16|s16|u8|s8)[ \t]*\)[ \t]*)*)({IDENT})[ \t]*;[ \t]*\n"));
    for copy in finditer(&copy_re, body, 0, body.len()) {
        let (local, param) = (g(group(body, &copy, 1)), g(group(body, &copy, 3)));
        let (from, to) = (copy[0].unwrap(), copy[1].unwrap());
        let Some(ptype) = lookup(&params, &cs(&param)).map(|t| g(t)) else { continue };
        if local == param || lookup(&params, &cs(&local)).is_some() { continue; }
        let before = &body[..from];
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() { continue; }
        let declaration = finditer(&re_m(&format!(r"^[ \t]*(?!return\b|goto\b)({TYPE})((?:\s*\*)*)\s*\b{local}[ \t]*;[ \t]*\n")), body, 0, body.len());
        let [declaration] = &declaration[..] else { continue };
        let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
        let mut ltype = g(&norm(group(body, declaration, 1)));
        let stars: String = group(body, declaration, 2).iter().filter(|&&c| c == '*').collect();
        if !stars.is_empty() { ltype = format!("{ltype} {stars}"); }
        let taken = |n: &str| re(&format!(r"(?<!&)&\s*{n}\b")).search(body, 0).is_some();
        if assigned(body, &local, (from, to)) || assigned(body, &param, (from, from)) || taken(&local) || taken(&param) { continue; }
        let word = |n: &str| re(&format!(r"(?<![\w.>])(?<!->){n}\b"));
        if finditer(&word(&local), before, 0, from).iter().any(|m| !(ds..de).contains(&m[0].unwrap())) { continue; }
        // what the copy keeps of the parameter: every narrow cast on the way, and the local's own type
        let casts = g(group(body, &copy, 2));
        let mut kinds: Vec<String> = casts.split(|c: char| !c.is_alphanumeric()).filter(|k| is_narrow(k)).map(str::to_string).collect();
        if is_narrow(&ltype) { kinds.push(ltype.clone()); }
        kinds.dedup();
        let mut edits: Vec<Edit> = vec![(base + from, base + to, vec![]), (base + ds, base + de, vec![])];
        let held = match &kinds[..] {
            [] if ltype == ptype => ptype.clone(),
            [] if is_word(&ltype) && (is_word(&ptype) || is_narrow(&ptype)) => ptype.clone(),
            [one] if *one == ptype => ptype.clone(),
            [one] if is_word(&ptype) && (is_word(&ltype) || is_narrow(&ltype)) => {
                // a word parameter becomes the narrow one only when no read of it is whole
                let whole = finditer(&word(&param), body, 0, body.len()).iter().any(|m| {
                    re(&format!(r"\(\s*{one}\s*\)\s*\Z")).search(&body[..m[0].unwrap()], 0).is_none()
                });
                let head = &part.clean[..part.opening];
                let list = re(r"\(([^()]*)\)\s*\Z").search(head, 0)?;
                let typed = re(&format!(r"({TYPE})\s+{param}\s*(?:,|\))")).search(head, list[0]?);
                let Some(typed) = typed.filter(|_| !whole) else { continue };
                edits.push((typed[2]?, typed[3]?, cs(one)));
                one.clone()
            }
            _ => continue,
        };
        // the local's own word type where it says how the value compares
        let put = if is_word(&ltype) && (ltype.starts_with('u') != held.starts_with('u') && is_word(&held) || ltype.starts_with('u') && is_narrow(&held)) {
            format!("({ltype}) {param}")
        } else {
            param.clone()
        };
        for read in finditer(&word(&local), body, to, body.len()) {
            edits.push((base + read[0].unwrap(), base + read[1].unwrap(), cs(&put)));
        }
        return Some(edit(source, &edits));
    }
    None
}

/// Every such copy dropped, when at least one of them goes through a cast (`singles` has the plain ones).
fn cast_copies(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let cast = re_m(&format!(r"^[ \t]*{IDENT}[ \t]*=[ \t]*(?:\([ \t]*[su]\d+[ \t]*\)[ \t]*)+{IDENT}[ \t]*;"));
    cast.search(part.body(), 0)?;
    let mut text = cast_copy(source, name)?;
    for _ in 0..32 {
        match cast_copy(&text, name) { Some(next) => text = next, None => break }
    }
    Some(text)
}

/// Every `u8`/`s8`/`u16`/`s16` parameter of `name` declared `s32`.
fn widened(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let head = slice(&part.clean, 0, part.opening);
    let sig = re(r"\(([^()]*)\)\s*$").search(head, 0)?;
    let (start, end) = (sig[2]?, sig[3]?);
    let narrow = re(&format!(r"(?<![\w])(?:u8|s8|u16|s16)\b(?=\s+{IDENT}\s*(?:,|$))"));
    let edits: Vec<Edit> = finditer(&narrow, &head[start..end], 0, end - start)
        .iter()
        .map(|m| (start + m[0].unwrap(), start + m[1].unwrap(), cs("s32")))
        .collect();
    (!edits.is_empty()).then(|| edit(source, &edits))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Text, Text)> {
    let mut result = singles(source, name);
    if result.len() > 1 {
        let mut text = source.to_vec();
        // Every copy, not only the three offered alone: a function that copies all its parameters at entry needs all
        // of them gone before the judge sees any gain.
        for _ in 0..8 {
            let offered = singles(&text, name);
            if offered.is_empty() { break; }
            text = offered[0].1.clone();
        }
        // A narrow parameter the copies hid is often a word in the target (stored, never re-extended): offer both.
        if let Some(wide) = widened(&text, name) { result.insert(0, (cs(FAMILY), wide)); }
        if result.iter().all(|i| text != i.1) { result.insert(0, (cs(FAMILY), text)); }
    }
    if let Some(text) = cast_copies(source, name) {
        if result.iter().all(|i| text != i.1) { result.insert(0, (cs(FAMILY), text)); }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_copy_drop_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_all_four_entry_copies_and_offers_the_narrow_parameter_as_a_word() {
        let source = cs("void f(u32 a, u8 b, f32 c, f32 d, f32 e) {\n    f32 x;\n    f32 y;\n    f32 z;\n    u32 i;\n\n    x = e;\n    y = c;\n    z = d;\n    i = a;\n    G = x + y + z + i + b;\n}\n");
        let found: Vec<String> = variants(&source, &cs("f"), &cs("")).iter().map(|(_, t)| g(t)).collect();
        assert!(found[0].contains("G = e + c + d + a + b;"), "{}", found[0]);
        assert!(found[0].contains("u8 b"));
        assert!(found[1].contains("G = e + c + d + a + b;") && found[1].contains("void f(u32 a, s32 b,"), "{}", found[1]);
    }

    fn first(source: &str) -> Option<String> {
        cast_copies(&cs(source), &cs("f")).map(|t| g(&t))
    }

    const FRAME: &str = "void f(s32 *a, u16 b, s32 c, s32 d) {\n    s32 *sp0;\n    s32 sp4;\n    s32 sp8;\n    s32 spC;\n    u16 n;\n    s32 i;\n\n    sp0 = a;\n    sp4 = (s32) b;\n    sp8 = (s32) (u16) c;\n    n = (u16) d;\n    spC = (s32) n;\n    for (i = 0; i != spC; i++) {\n        sp0[i] = sp4 + sp8;\n    }\n}\n";

    #[test]
    fn copies_through_casts_go_and_the_word_parameters_take_the_casts_type() {
        assert_eq!(first(FRAME).unwrap(), "void f(s32 *a, u16 b, u16 c, u16 d) {\n    s32 i;\n\n    for (i = 0; i != d; i++) {\n        a[i] = b + c;\n    }\n}\n");
    }

    #[test]
    fn a_copy_that_is_written_or_a_parameter_read_whole_stays() {
        // the local steps: its copy stays, the others go
        let stepped = first(&FRAME.replace("        sp0[i] =", "        sp4 += 1;\n        sp0[i] =")).unwrap();
        assert!(stepped.contains("sp4 = (s32) b;") && stepped.contains("a[i] = sp4 + c;"), "{stepped}");
        // `c` is read whole as well: it is not a halfword
        let whole = first(&FRAME.replace("= sp4 + sp8;", "= sp4 + sp8 + c;")).unwrap();
        assert!(whole.contains("s32 c, u16 d") && whole.contains("sp8 = (s32) (u16) c;"), "{whole}");
        // an address taken, and an unsigned local's comparisons
        let address = first(&FRAME.replace("    for (", "    g(&sp4);\n    for (")).unwrap();
        assert!(address.contains("sp4 = (s32) b;"), "{address}");
        assert!(first(&FRAME.replace("s32 sp8;", "u32 sp8;")).unwrap().contains("a[i] = b + (u32) c;"));
        // no cast at all is the older children's
        assert!(first("void f(s32 a) {\n    s32 b;\n\n    b = a;\n    g(b);\n}\n").is_none());
    }
}
