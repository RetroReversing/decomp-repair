//! Rust-only repair: every signed power-of-two division of a single-use value local, written with the value's expression
//! in place (`v = a * b; x = v / 0x1000;` -> `x = (s32) (a * b) / 0x1000;`), all at once; m2c's raw sign-bias blocks
//! (`v = E; if (v < 0) { v += 0xFFF; } x = v >> 0xC;`) are read as the division they are.
//!
//! An SN64 GCC 2.7.2 renderer loop (1,083 instructions, `-O2`) scales a matrix row and takes twelve dot products, each
//! through such a block. `signed_division` and `sign_bias_block_divide` write `v / 0x1000` and keep `v`; that did nothing
//! (590 -> 590). With the expression in the division (all twenty sites in one child: eight or twelve alone also did
//! nothing) the inner loop's RTL grows past loop.c's threshold for moving the `== 1` comparison constant out of the loop
//! (976 -> 978 insns), so it is rematerialised inside it as the target does (590 -> 390). A single site moved per child
//! can't be scored on the way, so the beam never got there.
//!
//! A site: `v = E;` (v an integer local with no other use) directly followed by a statement holding `v / K` (K a power of
//! two), or by the sign-bias `if` and then a statement holding `v >> k` with K-1 added. Children: every site, and every
//! site of each divisor when there are several.
use super::renderer_loop_shapes::{
    apply, assigned_at, declaration, function, literal, occurrences, own_lines, skip_ws, statement_end, token_end,
    Function, INT_TYPES,
};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "division_operand_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

struct Site {
    divisor: i64,
    edits: Vec<(usize, usize, String)>,
}

fn hex(v: i64) -> String {
    format!("0x{v:X}")
}

/// The site whose value assignment `v = E;` starts at `at` (the `v`), if any.
fn site(f: &Function, at: usize, v: &str, cast: &str) -> Option<Site> {
    let b = f.clean.as_bytes();
    let eq = skip_ws(b, at + v.len());
    let semi = statement_end(b, eq, f.end)?;
    let expr = f.text[eq + 1..semi].trim().to_string();
    if expr.is_empty() || occurrences(b, eq, semi, v).len() > 0 {
        return None;
    }
    let (line_start, line_end) = own_lines(&f.text, at, semi + 1)?;
    let uses = occurrences(b, semi, f.end, v);
    let mut next = skip_ws(b, semi + 1);
    let mut edits = vec![(line_start, line_end, String::new())];
    let (shift, bias) = if super::renderer_loop_shapes::word_at(b, next, "if") {
        // the sign-bias block: `if (v < 0) { v += M; }`, then `.. v >> k ..`
        let squeezed_end = super::renderer_loop_shapes::close(b, skip_ws(b, skip_ws(b, next + 2)))?;
        let open = skip_ws(b, squeezed_end);
        if b.get(open) != Some(&b'{') {
            return None;
        }
        let block_end = super::renderer_loop_shapes::close(b, open)?;
        let squeezed: String = f.clean[next..block_end].split_whitespace().collect();
        let head = format!("if({v}<0){{{v}+=");
        let mask = literal(squeezed.strip_prefix(&head)?.strip_suffix(";}")?)?;
        let (block_line, block_line_end) = own_lines(&f.text, next, block_end)?;
        edits.push((block_line, block_line_end, String::new()));
        next = skip_ws(b, block_end);
        (true, mask)
    } else {
        (false, 0)
    };
    // the one statement that uses the value, right after
    let stop = statement_end(b, next, f.end)?;
    let inside: Vec<usize> = uses.iter().copied().filter(|&u| u >= next && u < stop).collect();
    let expected = if shift { 3 } else { 1 };
    if uses.len() != expected || inside.len() != 1 {
        return None;
    }
    let u = inside[0];
    let op = skip_ws(b, u + v.len());
    let (op_text, k_at) = if b.get(op..op + 2) == Some(b">>") {
        (">>", skip_ws(b, op + 2))
    } else if b.get(op) == Some(&b'/') {
        ("/", skip_ws(b, op + 1))
    } else {
        return None;
    };
    let k_end = token_end(b, k_at);
    let k = literal(&f.clean[k_at..k_end])?;
    let divisor = match (shift, op_text) {
        (true, ">>") if (1..31).contains(&k) && bias == (1i64 << k) - 1 => 1i64 << k,
        (false, "/") if k > 1 && k & (k - 1) == 0 => k,
        _ => return None,
    };
    if assigned_at(b, u, v.len()) {
        return None;
    }
    edits.push((u, k_end, format!("({cast}) ({expr}) / {}", hex(divisor))));
    Some(Site { divisor, edits })
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let b = f.clean.as_bytes();
    let mut sites: Vec<Site> = vec![];
    let mut checked: Vec<String> = vec![];
    let mut i = f.open;
    while i < f.end {
        let e = token_end(b, i);
        if e == i || (i > 0 && super::renderer_loop_shapes::is_ident(b[i - 1])) {
            i += 1;
            continue;
        }
        let v = &f.clean[i..e];
        if assigned_at(b, i, v.len()) {
            let start = super::renderer_loop_shapes::statement_start(b, i);
            let known = checked.iter().any(|c| c == v);
            if start == i && !known {
                if let Some((ty, ..)) = declaration(&f, v) {
                    if INT_TYPES.contains(&ty.as_str()) {
                        let cast = if ty.starts_with('u') || ty.starts_with("unsigned") { "u32" } else { "s32" };
                        if let Some(s) = site(&f, i, v, cast) {
                            sites.push(s);
                        }
                    }
                } else {
                    checked.push(v.to_string());
                }
            }
        }
        i = e;
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |chosen: Vec<&Site>| {
        if chosen.is_empty() {
            return;
        }
        let edits: Vec<_> = chosen.iter().flat_map(|s| s.edits.iter().cloned()).collect();
        if let Some(child) = apply(&f.text, edits) {
            let item = (cs(FAMILY), cs(&child));
            if !out.contains(&item) {
                out.push(item);
            }
        }
    };
    push(sites.iter().collect());
    let mut divisors: Vec<i64> = sites.iter().map(|s| s.divisor).collect();
    divisors.sort();
    divisors.dedup();
    if divisors.len() > 1 {
        for d in divisors {
            push(sites.iter().filter(|s| s.divisor == d).collect());
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "division_operand_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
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

    const SRC: &str = "void f(s16 *p, s32 *q) {\n    s32 var_v0;\n    s32 var_v0_2;\n    s32 var_v0_3;\n\n    var_v0 = p[0] * q[1];\n    if (var_v0 < 0) {\n        var_v0 += 0xFFF;\n    }\n    p[0] = (s16) (var_v0 >> 0xC);\n    var_v0_2 = (s32) ((u32) q[0] - (u32) q[2]);\n    q[3] = var_v0_2 / 0x20000;\n    var_v0_3 = q[4];\n    q[5] = var_v0_3 / 3;\n}\n";

    #[test]
    fn writes_every_division_with_its_value_in_place() {
        let out = run(SRC);
        assert_eq!(out.len(), 3, "{out:#?}");
        let all = &out[0];
        assert!(all.contains("    p[0] = (s16) ((s32) (p[0] * q[1]) / 0x1000);\n"), "{all}");
        assert!(all.contains("    q[3] = (s32) ((s32) ((u32) q[0] - (u32) q[2])) / 0x20000;\n"), "{all}");
        assert!(!all.contains("var_v0 = ") && !all.contains("var_v0_2 = ") && !all.contains("if (var_v0"), "{all}");
        // not a power of two: kept
        assert!(all.contains("    var_v0_3 = q[4];\n    q[5] = var_v0_3 / 3;\n"), "{all}");
        assert!(out[1].contains("/ 0x1000") && out[1].contains("q[3] = var_v0_2 / 0x20000;"), "{}", out[1]);
        assert!(out[2].contains("var_v0 >> 0xC") && out[2].contains("/ 0x20000"), "{}", out[2]);
    }

    #[test]
    fn reads_a_site_that_starts_a_case() {
        let src = "void f(s32 *q, s32 k) {\n    s32 v;\n\n    switch (k) {\n    case 0:\n        v = q[0] * q[1];\n        if (v < 0) {\n            v += 0xFFF;\n        }\n        q[2] = (v >> 0xC) + q[3];\n        break;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("    case 0:\n        q[2] = ((s32) (q[0] * q[1]) / 0x1000) + q[3];\n        break;"), "{}", out[0]);
    }

    #[test]
    fn leaves_a_value_used_again() {
        let src = "void f(s32 *q) {\n    s32 v;\n\n    v = q[0] * q[1];\n    q[3] = v / 0x1000;\n    q[4] = v;\n}\n";
        assert!(run(src).is_empty());
        let wrong_bias = "void f(s32 *q) {\n    s32 v;\n\n    v = q[0];\n    if (v < 0) {\n        v += 0xFF;\n    }\n    q[1] = v >> 0xC;\n}\n";
        assert!(run(wrong_bias).is_empty());
    }
}
