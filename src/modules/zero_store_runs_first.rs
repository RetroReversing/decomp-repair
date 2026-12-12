//! A run of constant stores (`q[0].vx = q[2].vx = -100; ... q[0].vz = q[1].vz = 0; ...`) reordered so the zero
//! stores come first: `a = b = -100; c = d = 0; e = 80;` -> `c = d = 0; a = b = -100; e = 80;`.
//!
//! An N64 entity renderer (SN64 GCC 2.7.2) fills two four-vertex boxes with chained constant stores. The target's
//! `sw $zero` stores sit at the top of that block, so the original wrote the zero chains before the others; with them
//! in the middle the scheduler keeps them there and the counter and sentinel stores around the block land on the
//! wrong side of it. Measured: with the box zeros moved and the zeroed counter left after the run, 125 -> 5 (every zero
//! moved, the counter too: 25). `statement_slide` moves one statement at a time and never reaches it: one zero chain
//! moved alone scores worse.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_store_runs_first",
    families: &["zero_store_runs_first"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "zero_store_runs_first";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_zero(t: &str) -> bool {
    let t = t.trim();
    t == "0" || t == "0x0" || t == "0.0f" || t == "0.0" || t == "NULL" || t == "0u" || t == "0U"
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // one target: a name with member and constant-index accesses; a constant: a signed number or NULL
    let target = format!(r"{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[\s*[0-9]+\s*\])*");
    let constant = r"(?:-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+(?:\.[0-9]*)?)[uUlLfF]*|NULL)";
    let stmt = re(&format!(r"[ \t]*((?:{target}\s*=(?!=)\s*)+)({constant})\s*;[ \t]*\n"));
    let hits = finditer(&stmt, clean, part.opening + 1, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut k = 0;
    while k < hits.len() {
        // a run of adjacent constant stores
        let mut j = k + 1;
        while j < hits.len() && span(&hits[j], 0).0 == span(&hits[j - 1], 0).1 {
            j += 1;
        }
        let run = &hits[k..j];
        k = j;
        if run.len() < 3 {
            continue;
        }
        // every target assigned once in the run, so the order cannot change a value
        let mut targets: Vec<String> = vec![];
        let mut distinct = true;
        for h in run {
            for t in text(group(clean, h, 1)).split('=').map(|t| t.split_whitespace().collect::<String>()) {
                if t.is_empty() {
                    continue;
                }
                if targets.contains(&t) {
                    distinct = false;
                }
                targets.push(t);
            }
        }
        if !distinct {
            continue;
        }
        let zero: Vec<bool> = run.iter().map(|h| is_zero(&text(group(clean, h, 2)))).collect();
        let first_other = zero.iter().position(|z| !z);
        let Some(first_other) = first_other else { continue };
        // already zero-first: no zero after a non-zero
        if !zero[first_other..].iter().any(|z| *z) {
            continue;
        }
        let (start, end) = (span(&run[0], 0).0, span(&run[run.len() - 1], 0).1);
        let pieces: Vec<String> = run.iter().map(|h| text(&source[span(h, 0).0..span(h, 0).1])).collect();
        let mut zeros_first: Vec<String> = vec![];
        for (p, z) in pieces.iter().zip(&zero) {
            if *z {
                zeros_first.push(p.clone());
            }
        }
        // the run with every zero store first, and each zero store alone moved to the front of the run
        let mut orders: Vec<String> = vec![];
        let mut all = zeros_first.clone();
        all.extend(pieces.iter().zip(&zero).filter(|(_, z)| !**z).map(|(p, _)| p.clone()));
        orders.push(all.concat());
        // the zero stores as one block before the first non-zero store, in their own order (a block of them moved up)
        let mut block: Vec<String> = pieces[..first_other].to_vec();
        block.extend(pieces[first_other..].iter().zip(&zero[first_other..]).filter(|(_, z)| **z).map(|(p, _)| p.clone()));
        block.extend(pieces[first_other..].iter().zip(&zero[first_other..]).filter(|(_, z)| !**z).map(|(p, _)| p.clone()));
        orders.push(block.concat());
        // only the stores into memory (members, elements) moved up; zeroed locals (a counter) stay where they were.
        // From the 125 above this is the one that scores 5: the counter's own store belongs after the boxes.
        let memory: Vec<bool> = run
            .iter()
            .map(|h| text(group(clean, h, 1)).chars().any(|c| c == '.' || c == '[' || c == '>'))
            .collect();
        let moved = |i: usize| zero[i] && memory[i] && i > first_other;
        let mut stores: Vec<String> = pieces[..first_other].to_vec();
        stores.extend((first_other..pieces.len()).filter(|&i| moved(i)).map(|i| pieces[i].clone()));
        stores.extend((first_other..pieces.len()).filter(|&i| !moved(i)).map(|i| pieces[i].clone()));
        orders.push(stores.concat());
        for order in orders {
            let candidate = edit(source, &[(start, end, cs(&order))]);
            if candidate.as_slice() != source && !out.iter().any(|(_, c)| *c == candidate) {
                out.push((cs(FAMILY), candidate));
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
        "zero_store_runs_first.variants" => {
            Some(list(&variants(&super::fmt::text(a[0]), &super::fmt::text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    V q[4];\n    g();\n    q[0].vx = q[2].vx = -100;\n    q[1].vx = q[3].vx = 100;\n    q[0].vz = q[1].vz = 0;\n    q[2].vz = q[3].vz = 0;\n    q[0].vy = 80;\n    h(q);\n}\n";

    #[test]
    fn moves_the_zero_chains_to_the_front() {
        let got = run(SRC);
        assert!(!got.is_empty());
        assert!(
            got[0].contains("    g();\n    q[0].vz = q[1].vz = 0;\n    q[2].vz = q[3].vz = 0;\n    q[0].vx = q[2].vx = -100;\n    q[1].vx = q[3].vx = 100;\n    q[0].vy = 80;\n"),
            "{}",
            got[0]
        );
    }

    #[test]
    fn offers_the_memory_zeros_alone_before_a_zeroed_counter() {
        let src = SRC.replace("    q[0].vy = 80;\n", "    q[0].vy = 80;\n    last = -1;\n    count = 0;\n");
        let got = run(&src);
        assert!(got.iter().any(|g| g.contains("    q[0].vz = q[1].vz = 0;\n    q[2].vz = q[3].vz = 0;\n    count = 0;\n")), "{got:?}");
        assert!(
            got.iter().any(|g| g.contains("    q[2].vz = q[3].vz = 0;\n    q[0].vx = q[2].vx = -100;\n")
                && g.contains("    q[0].vy = 80;\n    last = -1;\n    count = 0;\n")),
            "{got:?}"
        );
    }

    #[test]
    fn leaves_runs_that_lead_with_zero_or_assign_twice() {
        assert!(run(&SRC.replace("    q[0].vy = 80;\n", "    q[0].vy = 0;\n").replace(
            "    q[0].vx = q[2].vx = -100;\n    q[1].vx = q[3].vx = 100;\n",
            ""
        ))
        .is_empty());
        // q[0].vx assigned twice: the order matters
        assert!(run(&SRC.replace("q[0].vy = 80;", "q[0].vx = 80;")).is_empty());
        // a short run
        assert!(run("void f(void) {\n    a = 1;\n    b = 0;\n    h();\n}\n").is_empty());
    }
}
