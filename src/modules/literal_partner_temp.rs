//! literal_partner_temp: a sum of three or more terms with one literal (`n = 0x1C + a * 4 + a * 12 + b * 60;`), its
//! literal and one other term first held in a new block-scoped local (`{ s32 t = a * 4 + 0x1C; n = t + a * 12 + b *
//! 60; }`).
//!
//! In one expression fold-const.c pulls the literal out of the chain and combine adds it back to whichever partial
//! sum it meets last, so the literal's `addiu` lands on the wrong term: a 714-instruction N64 model loader (SN64 GCC
//! 2.8.1 `-O2 -mfp64`) built `sll; addiu 0x1c` on the second product where the target added 0x1C to the first
//! (`sll $v0, $v1, 2; addiu $a0, $v0, 0x1c`). Staging the pair through a temporary keeps the pairing the source
//! wrote; staging through the destination itself (`n = a * 4 + 0x1C; n += ...`, `integer_chain_stage`,
//! `sum_compound_steps`) gave the pairing too but lengthened the destination's life and moved four registers
//! (3590 -> 3395 with the temporary, 4225 with the destination). One child per partner term, in source order.
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "literal_partner_temp",
    families: &["literal_partner_temp"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "literal_partner_temp";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The text without parentheses that wrap all of it.
fn unwrap(text: &str) -> &str {
    let mut t = text.trim();
    loop {
        if !t.starts_with('(') || !t.ends_with(')') {
            return t;
        }
        let mut depth = 0i32;
        for (k, c) in t.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && k != t.len() - 1 {
                        return t;
                    }
                }
                _ => {}
            }
        }
        t = t[1..t.len() - 1].trim();
    }
}

/// The top-level `+` terms of `text`, a sum in parentheses taken apart too. `None` when the text holds an operator of
/// lower precedence than `+` at the top (a `-`, shift, compare, logic, `?:`, comma, assignment), a cast of a whole
/// sum, or a sign or `++`/`--` that makes the split unsafe.
fn terms(text: &str, out: &mut Vec<String>) -> Option<()> {
    let t = unwrap(text);
    let chars: Vec<char> = t.chars().collect();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut parts: Vec<String> = vec![];
    for (k, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let next = chars.get(k + 1).copied();
            let prev = chars[..k].iter().rev().find(|c| !c.is_whitespace()).copied();
            if c == '-' && next == Some('>') {
                cur.push(c);
                continue;
            }
            if "<>=!&|^?:,".contains(c) || c == '-' {
                return None;
            }
            if c == '+' {
                if next == Some('+') || prev.map_or(true, |p| "+-*/%&|^<>=(,!~?:".contains(p)) {
                    return None;
                }
                parts.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
        }
        cur.push(c);
    }
    parts.push(cur.trim().to_string());
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    if parts.len() == 1 {
        out.push(t.to_string());
        return Some(());
    }
    for p in parts {
        let inner = unwrap(&p);
        if inner.len() != p.len() || p.starts_with('(') {
            // a parenthesised sum joins the chain; any other parenthesised term stays whole
            let mut sub = vec![];
            if terms(inner, &mut sub).is_some() && sub.len() > 1 {
                out.extend(sub);
                continue;
            }
        }
        out.push(p);
    }
    Some(())
}

fn literal(t: &str) -> bool {
    re(&format!(r"^{NUMBER}$")).search(&cs(unwrap(t)), 0).is_some()
}

fn fresh(source: &[char]) -> String {
    let text = st(source);
    let mut k = 0;
    loop {
        let name = if k == 0 { "literalSum".to_string() } else { format!("literalSum{k}") };
        if !re(&format!(r"\b{name}\b")).search(&cs(&text), 0).is_some() {
            return name;
        }
        k += 1;
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let body = slice(clean, lo, hi);
    let locals = locals_for(&part);
    let temp = fresh(source);
    let assign = re(&format!(r"(?:\A|(?<=[;{{}}:)]))\s*?([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]+?)\s*;"));
    let mut out: Vec<(String, Text)> = vec![];
    for m in assign.find_all(body) {
        let target = group(body, &m, 2);
        let Some(decl) = locals.iter().find(|d| d.name(&part) == target) else { continue };
        let start = m[0].unwrap();
        let depth: i32 = body[..start].iter().map(|&c| if c == '(' { 1 } else if c == ')' { -1 } else { 0 }).sum();
        if depth != 0 {
            continue;
        }
        let mut parts = vec![];
        if terms(&st(group(body, &m, 3)), &mut parts).is_none() || parts.len() < 3 {
            continue;
        }
        let lits: Vec<usize> = (0..parts.len()).filter(|&k| literal(&parts[k])).collect();
        if lits.len() != 1 {
            continue;
        }
        let lit = lits[0];
        let target = st(target);
        if parts.iter().any(|p| re(&format!(r"\b{target}\b")).search(&cs(p), 0).is_some()) {
            continue;
        }
        let ty = st(decl.type_(&part));
        let indent = st(group(body, &m, 1));
        let (s, e) = (lo + m[4].unwrap(), lo + m[1].unwrap());
        for k in (0..parts.len()).filter(|&k| k != lit) {
            let rest: Vec<&str> = (0..parts.len()).filter(|&j| j != k && j != lit).map(|j| parts[j].as_str()).collect();
            let text = format!(
                "{{\n{indent}  {ty} {temp} = {} + {};\n{indent}  {target} = {temp} + {};\n{indent}}}",
                parts[k],
                parts[lit],
                rest.join(" + ")
            );
            let child = edit(source, &[(s, e, cs(&text))]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_partner_temp.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_literal_is_staged_with_each_other_term() {
        let k = kids("void f(s32 a, s32 b) {\n    s32 n;\n\n    n = ((0x1C + (((u16) a) * 4)) + (((u16) a) * 12)) + (((u16) b) * 60);\n    g(n);\n}\n");
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(
            k[0].contains("    {\n      s32 literalSum = (((u16) a) * 4) + 0x1C;\n      n = literalSum + (((u16) a) * 12) + (((u16) b) * 60);\n    }\n"),
            "{}",
            k[0]
        );
        assert!(k[1].contains("literalSum = (((u16) a) * 12) + 0x1C;"), "{}", k[1]);
        assert!(k[2].contains("literalSum = (((u16) b) * 60) + 0x1C;"), "{}", k[2]);
    }

    #[test]
    fn a_fresh_name_is_chosen() {
        let k = kids("void f(s32 a, s32 b, s32 literalSum) {\n    u32 n;\n\n    n = a + b + 8 + literalSum;\n}\n");
        assert!(k[0].contains("u32 literalSum1 = a + 8;"), "{k:?}");
    }

    #[test]
    fn other_shapes_are_left_alone() {
        // two terms, a difference, two literals, a self update, a pointer or global destination, a for header
        assert!(kids("void f(s32 a) {\n    s32 n;\n\n    n = a + 4;\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    s32 n;\n\n    n = a - b + 4;\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    s32 n;\n\n    n = a + 2 + b + 4;\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    s32 n;\n\n    n = n + a + b + 4;\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    s32 *n;\n\n    n = a + b + 4;\n}\n").is_empty());
        assert!(kids("void f(s32 a, s32 b) {\n    s32 i;\n\n    for (i = a + b + 1; i < 9; i++) {\n    }\n}\n").is_empty());
    }
}
