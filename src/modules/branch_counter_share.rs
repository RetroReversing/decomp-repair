//! branch_counter_share: two loop counters of one type, one used only in the `if` arm and the other only in the `else`
//! arm of the same statement, written as one variable (`for (i = 0; ..; i++)` in both arms).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner, 105 -> 55 with
//! `unsigned_counter_conversion` and `goto_backward_loop`): global.c ranks a pseudo by `floor_log2(refs) * refs / live`,
//! and one variable is one pseudo with both arms' references and lives. The target's outer counter in one arm sits in
//! `$s1` above the inner loop's counter, which only the summed references explain; both arms' counters are in `$s1`.
//! m2c names each arm's counter apart (`var_s1`, `var_s3`), and `disjoint_local_merge` ranks pairs by distance and stops
//! at its limit before reaching two counters a long arm apart.
//!
//! Offered for each pair of locals declared with the same integer type (or `s32` and `u32`: the shared one is `u32`), each set to 0 and stepped by one (`+= 1`,
//! `++`), whose mentions lie wholly in the two arms of one `if`/`else`: the later one renamed to the earlier, its
//! declaration dropped.
use super::integer_repair_support::{edit, locals_for, view};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "branch_counter_share",
    families: &["branch_counter_share"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "branch_counter_share";
const LIMIT: usize = 6;
const WORD: &[&str] = &["s32", "u32", "int", "unsigned int", "unsigned"];
const UNSIGNED: &[&str] = &["u32", "unsigned int", "unsigned"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for p in open + 1..clean.len() {
        match clean[p] {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(p),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn open_of(clean: &[char], close: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    for p in (lo..close).rev() {
        match clean[p] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(p),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    // the then/else block pairs of every `if (..) { } else { }`
    let mut arms: Vec<((usize, usize), (usize, usize))> = vec![];
    for m in re(r"\}\s*else\s*\{").find_all(&clean[..hi]) {
        let (close_then, open_else) = (m[0].unwrap(), m[1].unwrap() - 1);
        if close_then < lo {
            continue;
        }
        let (Some(open_then), Some(close_else)) = (open_of(clean, close_then, lo), close_of(clean, open_else)) else { continue };
        arms.push(((open_then, close_then), (open_else, close_else)));
    }
    if arms.is_empty() {
        return vec![];
    }
    let decls = locals_for(&part);
    struct Counter {
        name: String,
        ty: String,
        decl: (usize, usize),
        type_span: (usize, usize),
        uses: Vec<(usize, usize)>,
    }
    let mut counters: Vec<Counter> = vec![];
    for d in &decls {
        let n = st(d.name(&part));
        let word = re(&format!(r"(?<![\w.>]){n}\b"));
        let set0 = re(&format!(r"(?<![\w.>]){n}\s*=\s*0\s*[;)]")).search(&clean[..hi], lo).is_some()
            || re(&format!(r"for\s*\(\s*{n}\s*=\s*0\s*;")).search(&clean[..hi], lo).is_some();
        let step = re(&format!(r"(?<![\w.>]){n}\s*(?:\+=\s*1\b|\+\+)|\+\+\s*{n}\b")).search(&clean[..hi], lo).is_some();
        if !set0 || !step {
            continue;
        }
        let uses: Vec<(usize, usize)> = word
            .find_all(&clean[..hi])
            .iter()
            .map(|h| (h[0].unwrap(), h[1].unwrap()))
            .filter(|&(s, _)| s >= lo && !(d.start <= s && s < d.end))
            .collect();
        counters.push(Counter { name: n, ty: st(d.type_(&part)), decl: (d.start, d.end), type_span: d.type_span, uses });
    }
    let mut out: Vec<(String, Text)> = vec![];
    for a in &counters {
        for b in &counters {
            let word = |t: &str| WORD.contains(&t);
            if a.name == b.name || !(a.ty == b.ty || word(&a.ty) && word(&b.ty)) || a.uses.is_empty() || b.uses.is_empty() || a.uses[0].0 > b.uses[0].0 {
                continue;
            }
            let inside = |c: &Counter, (o, e): (usize, usize)| c.uses.iter().all(|&(s, _)| o < s && s < e);
            if !arms.iter().any(|&(t, e)| inside(a, t) && inside(b, e)) {
                continue;
            }
            // drop the later declaration's whole line when it stands alone
            let (ds, de) = b.decl;
            let ls = clean[..ds].iter().rposition(|&c| c == '\n').map_or(ds, |p| p + 1);
            let le = clean[de..].iter().position(|&c| c == '\n').map_or(de, |p| de + p + 1);
            let alone = clean[ls..ds].iter().all(|c| c.is_whitespace()) && clean[de..le].iter().all(|c| c.is_whitespace());
            let mut edits = vec![if alone { (ls, le, vec![]) } else { (ds, de, vec![]) }];
            for &(s, e) in &b.uses {
                edits.push((s, e, cs(&a.name)));
            }
            // a signed and an unsigned word: the shared counter is unsigned (the one compared with `sltu`)
            if a.ty != b.ty && UNSIGNED.contains(&b.ty.as_str()) {
                let (ts, te) = a.type_span;
                edits.push((ts, te, cs(&b.ty)));
            }
            let child = edit(source, &edits);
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
        "branch_counter_share.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_arms_share_one_counter() {
        let src = "void func(s32 a, u32 n) {\n  u32 i;\n  u32 j;\n  u32 k;\n  if (a == 0)\n  {\n    for (i = 0; i < n; i++)\n    {\n      g(i);\n    }\n  }\n  else\n  {\n    j = 0;\n    do\n    {\n      for (k = 0; k < 2; k++)\n      {\n        h(j);\n      }\n      j += 1;\n    }\n    while (j < n);\n  }\n}\n";
        let got = kids(src);
        // `i` with `j`, and `i` with `k`
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("  u32 i;\n  u32 k;\n") && got[0].contains("        h(i);\n      }\n      i += 1;\n    }\n    while (i < n);"), "{}", got[0]);
    }

    #[test]
    fn a_signed_and_an_unsigned_counter_share_as_unsigned() {
        let got = kids("void func(s32 a) {\n  u32 i;\n  s32 j;\n  if (a) {\n    for (i = 0; i < 3; i++) { g(i); }\n  } else {\n    for (j = 0; j < 3; j++) { g(j); }\n  }\n}\n");
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("  u32 i;\n  if") && got[0].contains("for (i = 0; i < 3; i++) { g(i); }\n  }\n}"), "{}", got[0]);
        let got = kids("void func(s32 a) {\n  s32 i;\n  u32 j;\n  if (a) {\n    for (i = 0; i < 3; i++) { g(i); }\n  } else {\n    for (j = 0; j < 3; j++) { g(j); }\n  }\n}\n");
        assert!(got[0].starts_with("void func(s32 a) {\n  u32 i;\n  if"), "{}", got[0]);
    }

    #[test]
    fn left_alone() {
        // the types differ in width
        assert!(kids("void func(s32 a) {\n  s16 i;\n  u32 j;\n  if (a) {\n    for (i = 0; i < 3; i++) { g(i); }\n  } else {\n    for (j = 0; j < 3; j++) { g(j); }\n  }\n}\n").is_empty());
        // one is read after the if
        assert!(kids("void func(s32 a) {\n  u32 i;\n  u32 j;\n  if (a) {\n    for (i = 0; i < 3; i++) { g(i); }\n  } else {\n    for (j = 0; j < 3; j++) { g(j); }\n  }\n  h(j);\n}\n").is_empty());
    }
}
