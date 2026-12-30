//! Rust-only repair: a float local updated in place by a sum (`d = a + d;`, `d += a;`, `d = d + a;`) whose old value is
//! never read again, written into a fresh local instead (`t = a + d;`), the later reads of `d` becoming reads of `t`.
//!
//! Case: a 387-instruction effect spawner on a KMC GCC 2.7.2 N64 game (`-O2 -g`). Each `switch` arm sets a direction
//! `dir` and the shared tail turns it toward the caller's `angle` before `cosRad(dir)` / `sinRad(dir)`. With the sum
//! written back into `dir` (one pseudo, set in five places) the reload of the spilled `angle` and the home-position
//! loads came out in another order, the add's operands swapped (`add.s $f20,$f20,$f6` for the target's
//! `add.s $f20,$f6,$f20`) and the three copies took the wrong registers: 385. The same sum in a local of its own
//! (`a = angle + dir; cosRad(a); sinRad(a);`) was exact. No statement order or operand order of the in-place form
//! reached it (all 630 faithful orders of the seven tail statements were judged).
//!
//! Faithfulness: the rewrite only applies when, before the statement, the function names the local only as the target
//! of plain assignments that do not read it, and after the statement only reads it; so the old value of `d` is dead
//! once the sum is taken and every read after it sees the sum.
use super::integer_repair_support::{address_taken, edit, refs, view, Decl, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_sum_fresh_local",
    families: &["float_sum_fresh_local"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_sum_fresh_local";
const FLOAT: &str = r"(?:f32|float|f64|double)";
const LIMIT: usize = 8;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

/// Whether `between` leaves the block it starts in: a sum there is not on every path to what follows.
fn past_block(between: &[char]) -> bool {
    let mut depth = 0i64;
    between.iter().any(|&c| {
        depth += (c == '{') as i64 - (c == '}') as i64;
        depth < 0
    })
}

/// A name not yet used in the function: `sum`, `sum2`, ...
fn fresh(body: &[char]) -> String {
    for k in 1.. {
        let n = if k == 1 { "sum".to_string() } else { format!("sum{k}") };
        if re(&format!(r"\b{n}\b")).search(body, 0).is_none() {
            return n;
        }
    }
    unreachable!()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:goto|volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    // Float locals declared alone on their statement, once, and never address-taken.
    let decl_rx = re(&format!(r"\b(?P<ty>{FLOAT})\s+(?P<n>{IDENT})\s*;"));
    let mut locals: Vec<Decl> = vec![];
    for m in finditer(&decl_rx, clean, part.opening + 1, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix = rstrip(slice(clean, 0, start));
        if !matches!(prefix.last(), Some(';' | '{' | '}')) {
            continue;
        }
        let d = Decl { start, end, type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) };
        let n = d.name(&part).to_vec();
        let declared = re(&format!(r"\b{FLOAT}\s*\**\s*{}\s*(?=[;=,\[])", text(&escape(&n)))).find_all(part.body()).len();
        if declared == 1 && !address_taken(part.body(), &n) {
            locals.push(d);
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for decl in &locals {
        let d = text(decl.name(&part));
        let ty = text(decl.type_(&part)).trim().to_string();
        let de = text(&escape(&cs(&d)));
        // `d = a + d;`, `d = d + a;` and `d += a;` with a plain name or literal `a`.
        let forms = [
            (re(&format!(r"\b{de}\s*=\s*(?P<a>{IDENT}|[0-9.]+f?)\s*\+\s*{de}\s*;")), 0),
            (re(&format!(r"\b{de}\s*=\s*{de}\s*\+\s*(?P<a>{IDENT}|[0-9.]+f?)\s*;")), 1),
            (re(&format!(r"\b{de}\s*\+=\s*(?P<a>{IDENT}|[0-9.]+f?)\s*;")), 1),
        ];
        let uses = refs(&part, decl);
        for (rx, written_first) in &forms {
            for m in finditer(rx, clean, part.opening + 1, part.end) {
                let (stmt, end) = (m[0].unwrap(), m[1].unwrap());
                let a = text(group(clean, &m, 1));
                if a == d {
                    continue;
                }
                let before = rstrip(slice(clean, 0, stmt));
                if !matches!(before.last(), Some(';' | '{' | '}')) || decl.end > stmt {
                    continue;
                }
                // Before the statement: only `d = <expr without d>;`. After it: only reads.
                let mut ok = true;
                let mut writes = 0;
                for &(s, e) in &uses {
                    if s >= decl.start && s < decl.end {
                        continue;
                    }
                    if s >= stmt && s < end {
                        continue;
                    }
                    let rest = slice(clean, e, part.end);
                    let assigned = re(r"^\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)").search(rest, 0).is_some();
                    let stepped = re(r"^\s*(?:\+\+|--)").search(rest, 0).is_some()
                        || re(r"(?:\+\+|--)\s*$").search(slice(clean, part.opening, s), 0).is_some();
                    if s < stmt {
                        let plain = re(r"^\s*=(?!=)").search(rest, 0).is_some();
                        let starts = matches!(rstrip(slice(clean, 0, s)).last(), Some(';' | '{' | '}' | ':'));
                        if !(plain && starts) || stepped {
                            ok = false;
                            break;
                        }
                        // The right-hand side must not read `d`.
                        let semi = rest.iter().position(|&c| c == ';').unwrap_or(rest.len());
                        if re(&format!(r"\b{de}\b")).search(&rest[..semi], 0).is_some() {
                            ok = false;
                            break;
                        }
                        writes += 1;
                    } else if assigned || stepped || past_block(slice(clean, end, s)) {
                        ok = false;
                        break;
                    }
                }
                if !ok || writes == 0 {
                    continue;
                }
                let t = fresh(part.body());
                // Both operand orders: the add's operand order is a byte of the target.
                let sums = if *written_first == 0 {
                    [format!("{t} = {a} + {d};"), format!("{t} = {d} + {a};")]
                } else {
                    [format!("{t} = {d} + {a};"), format!("{t} = {a} + {d};")]
                };
                for sum in sums {
                    let mut edits = vec![(decl.end, decl.end, cs(&format!("\n    {ty} {t};")))];
                    edits.push((stmt, end, cs(&sum)));
                    for &(s, e) in &uses {
                        if s >= end {
                            edits.push((s, e, cs(&t)));
                        }
                    }
                    let cand = edit(source, &edits);
                    if cand != source && !out.iter().any(|(_, c)| *c == cand) {
                        out.push((cs(FAMILY), cand));
                    }
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_sum_fresh_local.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(x: &str) -> Vec<char> {
    super::fmt::text(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "f32 cosRad(f32);\nf32 sinRad(f32);\nextern f32 gX;\nextern f32 gZ;\nvoid func(f32 angle, s32 kind) {\n    f32 dir;\n    f32 c;\n    f32 s;\n    switch (kind) {\n    case 1:\n        dir = 1.0f;\n        break;\n    default:\n        dir = 2.0f;\n        break;\n    }\n    dir = angle + dir;\n    c = cosRad(dir);\n    s = sinRad(dir);\n    gX = c;\n    gZ = s;\n}\n";

    #[test]
    fn writes_the_sum_into_a_fresh_local() {
        let got: Vec<String> = variants(&cs(SRC), &cs("func")).iter().map(|(_, t)| text(t)).collect();
        assert!(
            got.iter().any(|t| t.contains("f32 sum;") && t.contains("sum = angle + dir;") && t.contains("cosRad(sum)") && t.contains("sinRad(sum)")),
            "{got:?}"
        );
        assert!(got.iter().any(|t| t.contains("sum = dir + angle;")), "{got:?}");
    }

    #[test]
    fn compound_form_too() {
        let src = SRC.replace("dir = angle + dir;", "dir += angle;");
        let got: Vec<String> = variants(&cs(&src), &cs("func")).iter().map(|(_, t)| text(t)).collect();
        assert!(got.iter().any(|t| t.contains("sum = dir + angle;") && t.contains("cosRad(sum)")), "{got:?}");
    }

    #[test]
    fn leaves_a_local_read_before_the_sum() {
        let src = SRC.replace("    dir = angle + dir;\n", "    gX = dir;\n    dir = angle + dir;\n");
        assert!(variants(&cs(&src), &cs("func")).is_empty());
    }

    #[test]
    fn leaves_a_local_written_after_the_sum() {
        let src = SRC.replace("    gZ = s;\n", "    gZ = s;\n    dir = 0.0f;\n");
        assert!(variants(&cs(&src), &cs("func")).is_empty());
    }
}
