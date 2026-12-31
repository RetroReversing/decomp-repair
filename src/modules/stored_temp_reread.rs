//! stored_temp_reread: a local m2c loaded only to store it and pass it on (`t = rec->end; ..; *p = t; if (g) f(t);`),
//! written as the store of the load and a read of the stored location (`*p = rec->end; if (g) f(*p);`).
//!
//! The game read the field into the destination and read the destination back for the call; m2c names the register
//! both used. On a C++ N64 game's 59-instruction range remapper (IDO 7.1, `-O2 -mips2 -G 0`) the temporary took a
//! register of its own and the call argument came straight from the load (150); storing the field directly and passing
//! `*arg0` gave the target's `lw $t0; sw $t0; ... move $a1, $t0` (150 -> 0). Each half alone is no better (the
//! reread alone left the value in a dead `$v0`, 50), so this offers them together, once per such local.
use super::integer_repair_support::{dominates, written_in};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stored_temp_reread";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ok(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn mentions(s: &str, w: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = s[from..].find(w) {
        let at = from + p;
        let before = s[..at].chars().next_back();
        let after = s[at + w.len()..].chars().next();
        if !before.is_some_and(ok) && !after.is_some_and(ok) && before != Some('.') && !s[..at].ends_with("->") {
            out.push(at);
        }
        from = at + w.len();
    }
    out
}

/// The line (start, end incl. newline) holding byte `at`.
fn line_of(s: &str, at: usize) -> (usize, usize) {
    let a = s[..at].rfind('\n').map_or(0, |p| p + 1);
    let b = s[at..].find('\n').map_or(s.len(), |p| at + p + 1);
    (a, b)
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    let body = &text[open..];
    let mut out = vec![];
    // candidate locals: `TYPE name;` lines of the opening block
    let mut at = body.find('\n').map_or(body.len(), |p| p + 1);
    let mut locals: Vec<(usize, usize, String)> = vec![];
    while at < body.len() {
        let end = body[at..].find('\n').map_or(body.len(), |p| at + p + 1);
        let t = body[at..end].trim();
        if t.is_empty() {
            at = end;
            continue;
        }
        let Some(b) = t.strip_suffix(';') else { break };
        if b.contains(['(', '=', '[', ',']) {
            break;
        }
        let n = b.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("").to_string();
        if !n.is_empty() && n.chars().all(ok) {
            locals.push((open + at, open + end, n));
        }
        at = end;
    }
    for (d0, d1, local) in locals {
        let uses = mentions(&text[d1..], &local).into_iter().map(|u| u + d1).collect::<Vec<_>>();
        if uses.len() < 3 {
            continue;
        }
        // first use: `local = EXPR;` on a line of its own
        let (a0, a1) = line_of(&text, uses[0]);
        let assign = text[a0..a1].trim();
        let Some(expr) = assign.strip_prefix(&format!("{local} = ")).and_then(|r| r.strip_suffix(';')) else { continue };
        if expr.contains(&local) || expr.contains('(') && expr.contains("func_") {
            continue;
        }
        // second use: `DEST = local;` with DEST a memory access
        let (s0, s1) = line_of(&text, uses[1]);
        let store = text[s0..s1].trim();
        let Some(dest) = store.strip_suffix(&format!(" = {local};")) else { continue };
        // a narrow local cuts the value; a destination not written as that type keeps more of it
        let words: Vec<&str> = text[d0..d1].split(|c: char| !ok(c) && c != '*').filter(|w| !w.is_empty()).collect();
        let narrow = words.first().filter(|w| ["s8", "u8", "s16", "u16", "char", "short"].contains(w)).filter(|_| !text[d0..d1].contains('*'));
        // the read back is then the same value only where the destination has the local's own type
        let held = narrow.map(|t| (if t.contains("16") || *t == "short" { 16 } else { 8 }, t.starts_with('u') || *t == "char"));
        if held.is_some_and(|t| super::temp_store_past_local_updates::dest_type(&text, dest) != Some(t)) {
            continue;
        }
        // the destination must not read the local itself (`a[t] = t;`): its uses would then fall inside the store line
        if !mentions(dest, &local).is_empty() || s0 < a1 {
            continue;
        }
        let memory = dest.starts_with('*') || dest.contains("->") || dest.ends_with(']');
        if !memory || dest.contains(' ') && !dest.starts_with('*') {
            continue;
        }
        // nothing between the load and the store may mention the destination's base
        let base: String = dest.trim_start_matches(['*', '(']).chars().take_while(|c| ok(*c)).collect();
        if base.is_empty() || !mentions(&text[a1..s0], &base).is_empty() {
            continue;
        }
        // nor any name the load reads
        let between = &text[a1..s0];
        let names: Vec<String> = expr
            .split(|c: char| !ok(c))
            .filter(|w| !w.is_empty() && !w.chars().next().unwrap().is_ascii_digit())
            .map(str::to_string)
            .collect();
        if names.iter().any(|n| !mentions(between, n).is_empty()) {
            continue;
        }
        let indent: String = text[s0..s1].chars().take_while(|c| c.is_whitespace()).collect();
        let mut child = String::new();
        child.push_str(&text[..d0]);
        child.push_str(&text[d1..a0]);
        child.push_str(&text[a1..s0]);
        child.push_str(&format!("{indent}{dest} = {expr};\n"));
        let mut last = s1;
        if uses[2..].iter().any(|&u| u < s1) {
            continue;
        }
        // a later read sees the stored value only past the store, with the destination neither rewritten nor moved
        let at = |p: usize| text[..p].chars().count();
        let clean = super::cs(&text);
        if uses[2..].iter().any(|&u| !dominates(&clean, at(s0), at(s1), at(u))) {
            continue;
        }
        // (the statement holding the last read writes only after it has read)
        let after = uses.last().map_or("", |&u| &text[s1..u]);
        let after = &after[..after.rfind([';', '{', '}']).map_or(0, |p| p + 1)];
        let again = super::pattern_repairs::re(&format!(r"{}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", super::escape(&super::cs(dest)).iter().collect::<String>()));
        if written_in(&clean, &super::cs(&base), at(s1), at(s1) + after.chars().count()) || again.search(&super::cs(after), 0).is_some() {
            continue;
        }
        for &u in &uses[2..] {
            child.push_str(&text[last..u]);
            child.push_str(dest);
            last = u + local.len();
        }
        child.push_str(&text[last..]);
        out.push((cs(FAMILY), cs(&child)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_temp_reread.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn stores_the_load_and_rereads_it() {
        let src = "s32 f(u32 *arg0) {\n  s32 i;\n  u32 t;\n  if (c) {\n    t = R[i].end;\n    j = 0;\n    *arg0 = t;\n    if (g != 0) {\n      p(s, t);\n    }\n  }\n  return 0;\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "s32 f(u32 *arg0) {\n  s32 i;\n  if (c) {\n    j = 0;\n    *arg0 = R[i].end;\n    if (g != 0) {\n      p(s, *arg0);\n    }\n  }\n  return 0;\n}\n"
        );
    }

    #[test]
    fn needs_a_store_of_the_local_and_a_later_read() {
        assert!(one("s32 f(u32 *arg0) {\n  u32 t;\n  t = R[0];\n  *arg0 = t;\n  return 0;\n}\n").is_empty());
        assert!(one("s32 f(u32 *arg0) {\n  u32 t;\n  t = R[0];\n  x = t;\n  p(t);\n  return 0;\n}\n").is_empty());
        assert!(one("s32 f(u32 *arg0) {\n  s32 i;\n  u32 t;\n  t = R[i];\n  i = 0;\n  *arg0 = t;\n  p(t);\n  return 0;\n}\n").is_empty());
        assert!(one("s32 f(u32 *arg0) {\n  u32 t;\n  t = R[0];\n  arg0 = q;\n  *arg0 = t;\n  p(t);\n  return 0;\n}\n").is_empty());
    }

    #[test]
    fn declines_a_destination_indexed_by_the_local() {
        // panicked: the index's use and the stored one share the store line, so a later slice started past its end
        assert!(one("s32 f(u32 *arg0) {\n  u32 t;\n  t = R[0];\n  arg0[t] = t;\n  p(t);\n  return 0;\n}\n").is_empty());
    }
    #[test]
    fn a_narrow_local_stored_wider_stays() {
        let src = |t: &str, d: &str| format!("void f(u32 *a) {{\n  {t} t;\n  t = R[0];\n  {d} = t;\n  p(t);\n}}\n");
        assert!(one(&src("u16", "*a")).is_empty());
        assert!(!one(&src("u16", "*(u16 *)a")).is_empty());
        assert!(!one(&src("u32", "*a")).is_empty());
        let typed = |t: &str| format!("extern u8 D_1[];\nvoid f(s32 i) {{\n  {t} t;\n  t = R[0] + 1;\n  D_1[i] = t;\n  p(t);\n}}\n");
        assert!(!one(&typed("u8")).is_empty());
        assert!(one(&typed("s8")).is_empty());
        assert!(one(&typed("u16")).is_empty());
        let later = |body: &str| format!("void f(u32 *a, s32 n) {{\n  u32 t;\n  if (n) {{\n    t = R[0];\n    *a = t;\n{body}}}\n");
        assert!(!one(&later("    p(t);\n  }\n")).is_empty());
        assert!(one(&later("  } else {\n    p(t);\n  }\n")).is_empty());
        assert!(one(&later("    a += 1;\n    p(t);\n  }\n")).is_empty());
        assert!(one(&later("    *a = 0;\n    p(t);\n  }\n")).is_empty());
        assert!(!one(&later("    *a = t | 1;\n  }\n")).is_empty());
    }
}
