//! Rust-only repair: sort consecutive independent `->m<HEX> = CONST;` stores into ascending offset order.
//!
//! N64 Gfx display-list macros write pairs of 32-bit words (`m0, m4; m8, mC; m10, m14; ...`).
//! When m2c emits them out of order (e.g. `m14`, `mC`, `m10`), sorting consecutive constant
//! struct-field stores by ascending hex offset restores GCC's original register allocation and
//! instruction schedule (exact 0-score match on A Bug's Life `func_8000B0BC`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "gfx_struct_store_ascending_order",
    families: &["gfx_struct_store_ascending_order"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "gfx_struct_store_ascending_order";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    // Match a single line like: `    (((Rec_... *) temp_a3)->m14) = 0x300000;` or `    p->m14 = 0;`
    let line_re = re(r"[ \t]*\(*[^\n;]*->m([0-9A-Fa-f]+)\)*\s*=\s*(?:0x[0-9A-Fa-f]+|-?[0-9]+)\s*;");

    let mut runs: Vec<Vec<(usize, usize, usize, String)>> = vec![];
    let mut cur: Vec<(usize, usize, usize, String)> = vec![];

    for m in finditer(&line_re, clean, part.opening, part.end) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        let Ok(off) = usize::from_str_radix(&to_string(group(clean, &m, 1)), 16) else {
            continue;
        };
        let text = to_string(&source[s..e]);
        if let Some(prev) = cur.last() {
            let gap = to_string(&clean[prev.1..s]);
            if gap.trim().is_empty() && gap.matches('\n').count() <= 1 {
                cur.push((s, e, off, text));
                continue;
            }
            if cur.len() >= 2 {
                runs.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
        cur.push((s, e, off, text));
    }
    if cur.len() >= 2 {
        runs.push(cur);
    }

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for run in runs {
        let mut sorted = run.clone();
        sorted.sort_by_key(|x| x.2);
        if sorted.iter().zip(run.iter()).all(|(a, b)| a.2 == b.2) {
            continue;
        }
        let span_start = run.first().unwrap().0;
        let span_end = run.last().unwrap().1;
        let replacement = sorted.iter().map(|x| x.3.as_str()).collect::<Vec<_>>().join("\n");
        let cand = edit(source, &[(span_start, span_end, cs(&replacement))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gfx_struct_store_ascending_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_out_of_order_gfx_stores() {
        let src = cs(
            "void func(Rec *p) {\n    p->m14 = 0x300000;\n    p->mC = 0;\n    p->m10 = 0xBA001402;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("p->mC = 0;\n    p->m10 = 0xBA001402;\n    p->m14 = 0x300000;")));
    }
}
