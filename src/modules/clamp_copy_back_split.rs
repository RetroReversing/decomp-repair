//! clamp_copy_back_split: m2c's clamp into a second local (`lim = 2; if (n < 3U) { lim = n; }`) followed by a new
//! use of the first one's register (`n = 0;` starting a counter), written as the game's clamp of the variable onto
//! itself: `n = lim;` after the `if`, the clamp's later reads as `n`, and the counter as a local of its own.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner, 550 -> 480): the target computes a
//! count in `$s3`, clamps it through `$v1` (`li $v1, 2; ...; move $v1, $s3`) and copies the result back
//! (`move $s3, $v1`): the source clamped the count in place (`count = count < 3 ? count : 2;` expands into a temporary
//! and a copy). m2c named the temporary `lim`, read it as the loop bound and reused the count's name for the next value
//! its register held (the outer loop's counter), so the copy and the count's long life were gone, and the bound and the
//! counter swapped registers. Each half alone is worse (the counter split alone 550 -> 600); together they are the
//! target's allocation.
//!
//! Offered for each `T = K; if (..V..) { T = V; }` (the inner store may sit in a `do { } while (0);` fence) where `V`
//! is a local next assigned, without being read first, by a later statement of the same function. A `do { } while (0);`
//! fence around the arm's store is dropped: it weights the value's references by one more loop depth.
use super::integer_repair_support::{edit, view, IDENT};
use super::arm_block_support::{indentation, line_start};
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_copy_back_split",
    families: &["clamp_copy_back_split"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "clamp_copy_back_split";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let clamp = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?\s*;\s*if\s*\(([^{{}};]*)\)\s*\{{\s*(?:do\s*\{{\s*)?({IDENT})\s*=\s*({IDENT})\s*;\s*(?:\}}\s*while\s*\(\s*0\s*\)\s*;\s*)?\}}"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    let mut at = lo;
    while let Some(m) = clamp.search(&clean[..hi], at) {
        at = m[1].unwrap();
        let temp = st(&clean[m[2].unwrap()..m[3].unwrap()]);
        let cond = st(&clean[m[4].unwrap()..m[5].unwrap()]);
        let (inner, value) = (st(&clean[m[6].unwrap()..m[7].unwrap()]), st(&clean[m[8].unwrap()..m[9].unwrap()]));
        let word = |v: &str| re(&format!(r"(?<![\w.>]){v}\b"));
        if inner != temp || value == temp || word(&value).search(&cs(&cond), 0).is_none() {
            continue;
        }
        let end = m[1].unwrap();
        // the value's next mention after the clamp must be an assignment that doesn't read it
        let Some(next) = word(&value).search(&clean[..hi], end) else { continue };
        let (ns, ne) = (next[0].unwrap(), next[1].unwrap());
        let Some(set) = re(r"\s*=(?!=)([^;]*);").match_at(clean, ne) else { continue };
        if word(&value).search(&clean[set[2].unwrap()..set[3].unwrap()], 0).is_some() {
            continue;
        }
        // its declaration, to give the later value a name of its own
        let decl = re_m(&format!(r"^([ \t]*)((?:unsigned\s+)?(?:s32|u32|int|s16|u16|s8|u8|short|char))[ \t]+{value}[ \t]*;[ \t]*\n"));
        let Some(d) = decl.search(&clean[..hi], lo) else { continue };
        let fresh = (2..).map(|k| format!("{value}_{k}")).find(|n| word(n).search(clean, 0).is_none()).unwrap();
        let mut edits = vec![(d[0].unwrap(), d[0].unwrap(), cs(&format!("{}{} {fresh};\n", st(&source[d[2].unwrap()..d[3].unwrap()]), st(&source[d[4].unwrap()..d[5].unwrap()]))))];
        let indent = st(&indentation(clean, m[0].unwrap() as isize).unwrap_or_default());
        let _ = line_start;
        edits.push((end, end, cs(&format!("\n{indent}{value} = {temp};"))));
        // the arm's store written plainly: a search's `do { } while (0);` fence there adds loop depth to the value's
        // references and lifts it above the loop counter (60 -> 0 on the spawner)
        if let Some(open) = (m[5].unwrap()..end).find(|&p| clean[p] == '{') {
            if re(r"\bdo\b").search(&clean[open..end], 0).is_some() {
                edits.push((open, end, cs(&format!("{{\n{indent}  {temp} = {value};\n{indent}}}"))));
            }
        }
        // the temporary's later reads (up to its next assignment) read the value instead
        let temp_set = re(&format!(r"(?<![\w.>]){temp}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)"));
        let stop = temp_set.search(&clean[..hi], end).map_or(hi, |s| s[0].unwrap());
        for r in word(&temp).find_all(&clean[..stop]) {
            if r[0].unwrap() >= end {
                edits.push((r[0].unwrap(), r[1].unwrap(), cs(&value)));
            }
        }
        for r in word(&value).find_all(&clean[..hi]) {
            if r[0].unwrap() >= ns {
                edits.push((r[0].unwrap(), r[1].unwrap(), cs(&fresh)));
            }
        }
        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_copy_back_split.variants" => {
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
    fn the_clamp_is_copied_back_and_the_counter_split() {
        let src = "void func(u32 a, s16 d) {\n  s32 n;\n  s32 lim;\n  u32 j;\n  n = a / d;\n  lim = 2;\n  if (((u32) n) < 3U)\n  {\n do { lim = n; } while (0);\n  }\n  n = 0;\n  do {\n    for (j = 0; j < ((u32) lim); j++) {\n      g(n);\n    }\n    n += 1;\n  } while (n < d);\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 1);
        let t = &got[0];
        assert!(t.contains("  s32 n_2;\n  s32 n;\n"), "{t}");
        assert!(t.contains("  if (((u32) n) < 3U)\n  {\n    lim = n;\n  }\n  n = lim;\n  n_2 = 0;"), "{t}");
        assert!(t.contains("j < ((u32) n)"), "{t}");
        assert!(t.contains("g(n_2);") && t.contains("n_2 += 1;") && t.contains("while (n_2 < d)"), "{t}");
    }

    #[test]
    fn left_alone() {
        // the value is read again before it is reassigned
        assert!(kids("void func(s32 a) {\n  s32 n;\n  s32 lim;\n  n = a;\n  lim = 2;\n  if (n < 3) {\n    lim = n;\n  }\n  g(n);\n  n = 0;\n  h(lim, n);\n}\n").is_empty());
        // the arm stores something else
        assert!(kids("void func(s32 a) {\n  s32 n;\n  s32 lim;\n  n = a;\n  lim = 2;\n  if (n < 3) {\n    lim = a;\n  }\n  n = 0;\n  h(lim, n);\n}\n").is_empty());
    }
}
