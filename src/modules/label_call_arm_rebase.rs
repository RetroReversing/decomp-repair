//! An arm that falls into a label whose run passes `&B` to a call, with the arm's `M2C_FIELD(&A, T, o)` accesses
//! rebased onto `&B` and the call copied into the arm (one child).
//!
//! The source has to say how `A` and `B` relate: somewhere in the function the same callee is passed `&A - K` (or
//! `&A + K`) as the argument that the label's run passes `&B` as, so `&B == &A - K`. The arm's accesses become
//! `M2C_FIELD(&B, T, o + K)`, and the arm gets its own `callee(&B, ...); goto after;` before the label (an `after:`
//! label is added behind the run's call). Neither edit helps alone.
//!
//! Why (KMC/SN GCC 2.7.2, a hypothesis read from local-alloc.c and measured on one function): written from `&A`, the
//! arm's base pointer is a block-local pseudo with no hard-register suggestion and takes `$v1`. Written from `&B`,
//! cse expresses the call's `&B` argument from that base, the base dies into `$a0` and local-alloc suggests `$a0` for
//! it; jump2's cross-jumping then merges the arm's call into the label's identical one, leaving the base in `$a0` and
//! the label's `lui` in place. A 1,233-instruction menu state machine (SN 2.7.2 -O1): 30 -> 1, then
//! `shared_return` -> 0.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "label_call_arm_rebase",
    families: &["label_call_arm_rebase"],
    needs: &["source", "name"],
    order: 164,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "label_call_arm_rebase";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn num(x: &str) -> Option<i64> {
    let x = x.trim();
    let (neg, body) = match x.strip_prefix('-') {
        Some(b) => (true, b.trim()),
        None => (false, x),
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        body.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn hex(v: i64) -> String {
    if v < 0 {
        format!("-0x{:X}", -v)
    } else if v < 10 {
        format!("{v}")
    } else {
        format!("0x{v:X}")
    }
}

/// `(callee, A, delta)` for every `callee(&A - K, ...)` / `callee(&A + K, ...)` first argument: `&B == &A + delta`.
fn relations(body: &[char]) -> Vec<(String, String, i64)> {
    let r = re(&format!(r"\b({IDENT})\s*\(\s*&({IDENT})\s*([-+])\s*(0x[0-9A-Fa-f]+|\d+)\s*,"));
    let mut out = vec![];
    for m in finditer(&r, body, 0, body.len()) {
        let Some(k) = num(&s(group(body, &m, 4))) else { continue };
        let delta = if group(body, &m, 3) == ['-'] { -k } else { k };
        let item = (s(group(body, &m, 1)), s(group(body, &m, 2)), delta);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// The `{` that opens the block holding `at`.
fn enclosing_open(clean: &[char], lo: usize, at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i > lo {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end);
    let body = &clean[lo..hi];
    let rels = relations(body);
    if rels.is_empty() {
        return vec![];
    }
    // `LABEL: [var = &B;] [LABEL2:] callee(var|&B, rest);`
    let run = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT})\s*:(?!:)\s*(?:({IDENT})\s*=\s*&({IDENT})\s*;\s*(?:{IDENT}\s*:(?!:)\s*)?)?({IDENT})\s*\(\s*(&?{IDENT})\s*,([^;]*)\)\s*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&run, clean, lo + 1, hi) {
        let label = s(group(clean, &m, 1));
        if label == "default" || label == "case" {
            continue;
        }
        let callee = s(group(clean, &m, 4));
        let arg = s(group(clean, &m, 5));
        let b = if let Some(sym) = arg.strip_prefix('&') {
            sym.to_string()
        } else if m[4].is_some() && s(group(clean, &m, 2)) == arg {
            s(group(clean, &m, 3))
        } else {
            continue;
        };
        let rest = s(&source[m[12].unwrap()..m[13].unwrap()]);
        let label_start = m[2].unwrap();
        let Some(open) = enclosing_open(clean, lo, label_start) else { continue };
        let arm = &source[open + 1..label_start];
        let arm_clean = &clean[open + 1..label_start];
        for (c, a, delta) in &rels {
            if *c != callee || *a == b {
                continue;
            }
            let field = re(&format!(r"M2C_FIELD\(\s*&{a}\s*,\s*([^,()]+?)\s*,\s*(-?\s*(?:0x[0-9A-Fa-f]+|\d+))\s*\)"));
            let hits = finditer(&field, arm_clean, 0, arm_clean.len());
            if hits.is_empty() {
                continue;
            }
            let mut new_arm = String::new();
            let mut last = 0;
            for h in &hits {
                let Some(o) = num(&s(group(arm, h, 2))) else { continue };
                new_arm.push_str(&s(&arm[last..h[0].unwrap()]));
                new_arm.push_str(&format!("M2C_FIELD(&{b}, {}, {})", s(group(arm, h, 1)), hex(o - delta)));
                last = h[1].unwrap();
            }
            new_arm.push_str(&s(&arm[last..]));
            let after = format!("{label}_after");
            if source.iter().collect::<String>().contains(&after) {
                continue;
            }
            let trimmed = new_arm.trim_end();
            let tail = &new_arm[trimmed.len()..];
            let mut text = s(&source[..open + 1]);
            text.push_str(trimmed);
            text.push_str(&format!("\n{callee}(&{b},{rest}); goto {after};{tail}"));
            text.push_str(&s(&source[label_start..m[1].unwrap()]));
            text.push_str(&format!("\n{after}: ;"));
            text.push_str(&s(&source[m[1].unwrap()..]));
            out.push((cs(FAMILY), cs(&text)));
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
        "label_call_arm_rebase.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 x) {
    if (x == 1) {
        M2C_FIELD(&menuStates, u8 *, 0) = 1;
        startMenuAnim(&menuStates - 0xF1, 3, 0x1E);
    } else {
        M2C_FIELD(&menuStates, u8 *, 0) = (u8) M2C_FIELD(&menuStates, u8 *, 1);
        M2C_FIELD(&menuStates, s8 *, 2) = 5;
block_118:
        var_a0_5 = &D_800BCFAC;
        startMenuAnim(var_a0_5, 3, 0x1E);
    }
    done();
}
";

    #[test]
    fn rebases_arm_and_copies_call() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(&D_800BCFAC, u8 *, 0xF1) = (u8) M2C_FIELD(&D_800BCFAC, u8 *, 0xF2);"), "{txt}");
        assert!(txt.contains("M2C_FIELD(&D_800BCFAC, s8 *, 0xF3) = 5;"), "{txt}");
        assert!(txt.contains("startMenuAnim(&D_800BCFAC, 3, 0x1E); goto block_118_after;"), "{txt}");
        assert!(txt.contains("startMenuAnim(var_a0_5, 3, 0x1E);\nblock_118_after: ;"), "{txt}");
        // the other arm keeps its own spelling
        assert!(txt.contains("M2C_FIELD(&menuStates, u8 *, 0) = 1;"), "{txt}");
    }

    #[test]
    fn needs_a_relation() {
        let src = SRC.replace("&menuStates - 0xF1", "&D_800BCFAC");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
