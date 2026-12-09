//! literal_term_regroup: a local updated from itself with a literal and other terms (`i = i - 1 + n;`), written as a
//! compound update whose addend carries the literal (`i += n - 1;`).
//!
//! fold-const.c reassociates `i - 1 + n` into `(i + n) - 1`, or the other way round, depending on how the source
//! groups the terms, and the grouping decides which value is built first: the target computed `addiu $v0, $s5, -1;
//! addu $s5, $v0, $s0` (one less than the counter, then the count) where `i = i - 1 + n` gave `addiu $s0, $s0, -1;
//! addu $s5, $s5, $s0` (SN64 GCC 2.8.1 `-O2`, an 821-instruction N64 image-table loader: 70 -> 60, and 10 -> 1 at the
//! end of the match). `i += n - 1` (equivalently `i = i + (n - 1)`) gave the target's. `reassociate` regroups chains of
//! `+ * | & ^` only, never across a `-`. Observed on one function; both groupings of the addend are offered.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "literal_term_regroup",
    families: &["literal_term_regroup"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "literal_term_regroup";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The top-level terms of a sum, each with its sign: `None` when a term is not a plain operand (a name, a literal, a
/// cast of one, a member or element read) or the sum has a leading sign.
fn terms(sum: &str) -> Option<Vec<(char, String)>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut sign = '+';
    let chars: Vec<char> = sum.chars().collect();
    for (k, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' if depth == 0 => {
                let prev = chars[..k].iter().rev().find(|c| !c.is_whitespace());
                let next = chars.get(k + 1);
                // `->`, `++`, `--` and a sign after an operator are not a split
                if c == '-' && next == Some(&'>') {
                    cur.push(c);
                    continue;
                }
                if next == Some(&c) || prev.map_or(true, |p| "+-*/%&|^<>=(,!~?:".contains(*p)) {
                    return None;
                }
                out.push((sign, cur.trim().to_string()));
                cur.clear();
                sign = c;
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push((sign, cur.trim().to_string()));
    let operand = re(&format!(r"^(?:\(\s*{IDENT}(?:\s+{IDENT})*\s*\**\s*\)\s*)?(?:{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[[^\[\]]+\])*|0[xX][0-9A-Fa-f]+[uUlL]*|\d+[uUlL]*)$"));
    out.iter().all(|(_, t)| !t.is_empty() && operand.search(&cs(t), 0).is_some()).then_some(out)
}

fn literal(t: &str) -> bool {
    t.chars().next().map_or(false, |c| c.is_ascii_digit())
}

fn join(terms: &[(char, String)]) -> String {
    let mut s = String::new();
    for (k, (sign, t)) in terms.iter().enumerate() {
        if k == 0 {
            if *sign == '-' {
                s.push('-');
            }
        } else {
            s.push_str(&format!(" {sign} "));
        }
        s.push_str(t);
    }
    s
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let assign = re(&format!(r"(?:\A|(?<=[;{{}}:)]))(\s*)({IDENT})\s*=(?!=)\s*([^;{{}}=]+?)\s*;"));
    let mut out: Vec<(String, Text)> = vec![];
    for m in assign.find_all(slice(clean, lo, hi)) {
        let body = slice(clean, lo, hi);
        let target = st(group(body, &m, 2));
        let Some(parts) = terms(&st(group(body, &m, 3))) else { continue };
        let Some(own) = parts.iter().position(|(s, t)| *s == '+' && *t == target) else { continue };
        let rest: Vec<(char, String)> = parts.iter().enumerate().filter(|(k, _)| *k != own).map(|(_, p)| p.clone()).collect();
        let (lits, others): (Vec<_>, Vec<_>) = rest.iter().cloned().partition(|(_, t)| literal(t));
        if lits.len() != 1 || others.is_empty() || others[0].0 != '+' || target.is_empty() || others.iter().any(|(_, t)| t.contains(&target)) {
            continue;
        }
        let (start, stop) = (lo + m[4].unwrap(), lo + m[1].unwrap());
        let mut addend = others.clone();
        addend.extend(lits.iter().cloned());
        for text in [format!("{target} += {};", join(&addend)), format!("{target} = {target} + ({});", join(&addend))] {
            let child = edit(source, &[(start, stop, cs(&text))]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_term_regroup.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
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
    fn the_literal_joins_the_other_term() {
        let k = kids("void f(u32 n) {\n    u32 i;\n\n    for (i = 0; i < n; i++) {\n        i = i - 1 + n;\n    }\n}\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[0].contains("        i += n - 1;\n"), "{}", k[0]);
        assert!(k[1].contains("        i = i + (n - 1);\n"), "{}", k[1]);
    }

    #[test]
    fn other_orders_and_members() {
        let k = kids("void f(Rec *p) {\n    s32 x;\n\n    x = g();\n    x = p->count + x + 4;\n    h(x);\n}\n");
        assert!(k.iter().any(|c| c.contains("    x += p->count + 4;\n")), "{k:?}");
    }

    #[test]
    fn calls_signs_and_plain_updates_are_left_alone() {
        assert!(kids("void f(void) {\n    s32 x;\n\n    x = x - 1 + g();\n}\n").is_empty());
        assert!(kids("void f(void) {\n    s32 x, y;\n\n    x = x + y;\n    x = -1 + x + y;\n    x = y - x + 1;\n}\n").is_empty());
        assert!(kids("void f(void) {\n    s32 x, y;\n\n    x = x * 2 + 1 + y;\n}\n").is_empty());
    }
}
