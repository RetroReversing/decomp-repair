//! A guard whose jump keeps a label of its own, for a Thumb target with `bne L; b end; L:` where the C gives one `beq end`.
//!
//! jump2 turns a conditional branch over a lone `b` into one branch unless a label stands between them. A label nothing uses is
//! deleted first, so it has to be counted and its user has to be deleted afterwards: `&&kept__` in an arm that is never entered,
//! which begins with a label another never-true arm jumps to (without that jump `delete_barrier_successors` removes the arm before
//! the count). Neither arm leaves an instruction.
//!
//! ```c
//! if (!(a)) { kept__: goto over__; }  if (b) { ...
//!     if ((u16)(u32) p & 0x20000) { p = 0; goto held__; }
//!     call(q);
//!     if ((u16)(u32) o & 0x40000) { held__: p = (T *) &&kept__; call(p); }
//! } over__: ;
//! ```
//!
//! Which call the arms stand around and which locals they test decides the registers, so a few of each are offered. For a real
//! long branch this does nothing: the pair is there already.
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, close_paren, contains, finditer, re, slice, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "kept_branch_label";
const LIMIT: usize = 36;
/// Calls the arms are put around, for one guard, the last first.
const CALLS: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "kept_branch_label",
    families: &["kept_branch_label"],
    needs: &["source", "name", "asm"],
    order: 185,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// Whether the listing has a conditional branch over a lone `b` and nothing else.
fn skips_a_branch(asm: &[char]) -> bool {
    let lines: Vec<String> = asm.split(|c| *c == '\n').map(|l| l.iter().collect::<String>().trim().to_string()).filter(|l| !l.is_empty()).collect();
    let op = |l: &str| l.split_whitespace().next().unwrap_or("").to_string();
    let code: Vec<&String> = lines.iter().collect();
    (0..code.len().saturating_sub(2)).any(|k| {
        let o = op(code[k]);
        let short = o.len() == 3 && o.starts_with('b') && !matches!(o.as_str(), "bic" | "blx");
        let to = code[k].split_whitespace().last().unwrap_or("");
        short && op(code[k + 1]) == "b" && code[k + 2].starts_with(to) && code[k + 2].trim_start_matches(to).trim_start().starts_with(':')
    })
}

struct Guard {
    from: usize,
    /// The first test and the rest of an `&&`.
    first: (usize, usize),
    rest: Option<(usize, usize)>,
    body: (usize, usize),
}

fn guards(l: &Locals) -> Vec<Guard> {
    let clean = &l.part.clean;
    let mut out = vec![];
    for m in finditer(&re(r"(?<=[;{}])\s*if\s*\("), clean, l.part.opening, l.part.end) {
        let open = m[1].unwrap() - 1;
        let Some(past) = close_paren(clean, open) else { continue };
        let Some(brace) = (past..clean.len()).find(|&k| !py_isspace(clean[k])).filter(|&k| clean[k] == '{') else { continue };
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        let next = (end..clean.len()).find(|&k| !py_isspace(clean[k])).unwrap_or(end);
        if clean[next..].starts_with(&['e', 'l', 's', 'e']) {
            continue;
        }
        let (mut depth, mut and, mut or) = (0i32, None, false);
        for k in open + 1..past - 1 {
            depth += matches!(clean[k], '(' | '[') as i32 - matches!(clean[k], ')' | ']') as i32;
            if depth == 0 && clean[k] == '&' && clean[k + 1] == '&' && and.is_none() {
                and = Some(k);
            }
            or |= depth == 0 && (clean[k] == '?' || clean[k] == '|' && clean[k + 1] == '|');
        }
        let and = and.filter(|_| !or);
        let from = (m[0].unwrap()..open).find(|&k| clean[k] == 'i').unwrap();
        out.push(Guard { from, first: (open + 1, and.unwrap_or(past - 1)), rest: and.map(|a| (a + 2, past - 1)), body: (brace, end) });
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u32") || contains(source, "kept__") || !skips_a_branch(asm) {
        return vec![];
    }
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let text = |s: (usize, usize)| l.part.source[s.0..s.1].iter().collect::<String>().trim().to_string();
    let bit = re(r"\(\(u16\)\s*(?:\(u32\)\s*)?\(?\w+\)? & 0x[0-9A-Fa-f]+0000\)").find_all(source).len() % 8;
    let mut out: Vec<(usize, Text)> = vec![];
    for (g, guard) in guards(&l).iter().enumerate() {
        // plain calls that are statements of their own, each in a block or the whole of an `if`
        let mut calls = vec![];
        for m in finditer(&re(&format!(r"(?<=[;{{}})])\s*({IDENT})\s*\(")), slice(clean, 0, guard.body.1), guard.body.0, guard.body.1) {
            let (word, open) = ((m[2].unwrap(), m[3].unwrap()), m[1].unwrap() - 1);
            if matches!(clean[word.0..word.1].iter().collect::<String>().as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof") {
                continue;
            }
            let Some(end) = close_paren(clean, open).filter(|&e| clean.get(e) == Some(&';') && e > open + 2) else { continue };
            calls.push((word.0, open, end + 1));
        }
        for (c, &(from, open, end)) in calls.iter().rev().take(CALLS).enumerate() {
            let mut depth = 0i32;
            let comma = (open + 1..end - 2).find(|&k| {
                depth += matches!(clean[k], '(' | '[') as i32 - matches!(clean[k], ')' | ']') as i32;
                depth == 0 && clean[k] == ','
            });
            let more = text((comma.unwrap_or(end - 2), end - 2));
            let call = text((from, open));
            // pointer and word locals that hold something here
            let known: Vec<usize> = (0..l.vars.len())
                .filter(|&k| {
                    let v = &l.vars[k];
                    l.known(&v.name, from) == Some(k) && !v.pinned && v.bytes() == Some(4) && (v.param || l.steps.iter().any(|s| s.span.1 <= from && s.writes.contains(&k)))
                })
                .collect();
            let mut pairs = 0;
            for &p in &known {
                for &o in &known {
                    if p == o || pairs >= 12 {
                        continue;
                    }
                    pairs += 1;
                    let (a, b) = (&l.vars[p], &l.vars[o]);
                    let (x, y): (String, String) = (a.name.iter().collect(), b.name.iter().collect());
                    let around = format!(
                        "{{ if ((u16)(u32) {x} & {:#X}) {{ {x} = 0; goto held__; }} {} if ((u16)(u32) {y} & {:#X}) {{ held__: {x} = ({}) &&kept__; {call}({x}{more}); }} }}",
                        0x10000usize << (bit + 1),
                        text((from, end)),
                        0x10000usize << (bit + 2),
                        a.spelled()
                    );
                    let rest = guard.rest.map_or(String::new(), |r| format!("if ({}) ", text(r)));
                    let edits: Vec<Edit> = vec![
                        (guard.from, guard.body.0, cs(&format!("if (!({})) {{ kept__: goto over__; }} {rest}", text(guard.first)))),
                        (from, end, cs(&around)),
                        (guard.body.1, guard.body.1, cs(" over__: ;")),
                    ];
                    let kinds = (a.stars == 0) as usize + (b.stars == 0) as usize;
                    out.push((pairs + kinds * 6 + c * 4 + g, edit(source, &edits)));
                }
            }
        }
    }
    out.sort_by_key(|o| o.0);
    out.into_iter().take(LIMIT).map(|o| (cs(FAMILY), o.1)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kept_branch_label.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: &str = "typedef unsigned int u32;\nvoid f(T *o, T *p) {\n    if (o->a != 0 && p->b) {\n        g(1);\n        call(o, 0);\n    }\n}\n";

    fn all(asm: &str) -> Vec<String> {
        variants(&cs(F), &cs("f"), &cs(asm)).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_guard_keeps_a_label_the_arms_count() {
        let out = all("\tcmp r0, #0\n\tbne .L4\n\tb .L2\n.L4:\n\tldr r0, [r1]\n");
        assert!(out[0].contains("if (!(o->a != 0)) { kept__: goto over__; } if (p->b) {"), "{}", out[0]);
        assert!(out[0].contains("{ if ((u16)(u32) o & 0x20000) { o = 0; goto held__; } call(o, 0); if ((u16)(u32) p & 0x40000) { held__: o = (T *) &&kept__; call(o, 0); } }\n    } over__: ;"), "{}", out[0]);
        assert!(out.len() <= LIMIT);
    }

    #[test]
    fn a_target_without_the_pair_gets_nothing() {
        assert!(all("\tcmp r0, #0\n\tbeq .L2\n\tldr r0, [r1]\n.L2:\n\tbx lr\n").is_empty());
    }
}
