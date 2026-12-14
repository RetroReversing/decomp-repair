//! A constant store to a global written just after an early exit (`if (t) goto failed; D[i] = 0;`), moved above the
//! exit (`D[i] = 0; if (t) goto failed;`).
//!
//! Found on a controller-pak setup loop built by SN GCC 2.8.1 (`-G0 -mips3 -O2`, 71 instructions): each pass clears
//! two global tables and then tests a bit; the target stores the first clear before the test and the second in the
//! test branch's delay slot, so both run on every pass. The saved best wrote the second clear after the exit (as m2c
//! read the delay slot), reorg then filled the slot with the first clear and the rows came out reordered (60). Moved
//! above the guard it was exact (60 -> 0). `exit_guard_slot_store_hoist` moves only write-only members of a local
//! aggregate, `exit_guard_assign_hoist` plain locals, and `statement_slide` does not cross a `goto`.
//!
//! This is a hypothesis the judge decides, not an equivalence: the store then also runs on the exit path. The rewrite
//! is offered only when the guard's test reads no memory (no `*`, `[`, `->` or `.`), has no effects, the stored value is
//! an integer literal and the store's address names a global declared before the function.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "exit_guard_global_store_hoist",
    families: &["exit_guard_global_store_hoist"],
    needs: &["source", "name"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "exit_guard_global_store_hoist";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_][A-Za-z0-9_]*";

type Text = Vec<char>;

/// A test that reads only registers: no call, assignment, increment or memory read.
fn register_test(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    if s.contains("++") || s.contains("--") || s.contains('[') || s.contains("->") || s.contains('.') {
        return false;
    }
    // `*` as a dereference (after an operator or an opening parenthesis), not as a multiplication.
    let deref = re(r"(?:^|[(=!<>&|+\-*/%^~,?:])\s*\*");
    if deref.search(t, 0).is_some() {
        return false;
    }
    if re(&format!(r"{IDENT}\s*\(")).search(t, 0).is_some() {
        return false;
    }
    let bare = s.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
    !bare.contains('=')
}

fn literal(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    re(r"^\s*\(?\s*-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*\)?\s*$").search(&cs(&s), 0).is_some()
}

/// The store's address names an identifier declared before the function (a global), and nothing in it has effects.
fn global_address(lhs: &[char], before: &[char]) -> bool {
    let s: String = lhs.iter().collect();
    if s.contains("++") || s.contains("--") || re(&format!(r"{IDENT}\s*\(\s*[^*)]")).search(lhs, 0).is_some_and(|m| {
        // A cast `(s16 *)` is fine; a call `f(x)` is not.
        let name: String = lhs[m[0].unwrap()..m[1].unwrap()].iter().collect();
        let word: String = name.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        !matches!(word.as_str(), "sizeof")
    }) {
        return false;
    }
    let before: String = before.iter().collect();
    finditer(&re(IDENT), lhs, 0, lhs.len()).iter().any(|h| {
        let word: String = lhs[h[0].unwrap()..h[1].unwrap()].iter().collect();
        word.starts_with("D_") || re(&format!(r"\bextern\b[^;]*\b{word}\b")).search(&cs(&before), 0).is_some()
    })
}

/// `variants(source, name)`: each qualifying store moved above its guard, all of them together first.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let guard = re(&format!(
        r"(?<=[;{{}}])(\s*)(if\s*\(([^{{}};]*)\)\s*(?:\{{\s*)?(?:goto\s+{IDENT}|return\b[^;{{}}]*)\s*;(?:\s*\}})?)(\s*)((\*[^;{{}}=]*|{IDENT}\s*\[[^;{{}}=]*\])\s*=(?!=)\s*([^;{{}}]+);)"
    ));
    let before = &clean[..part.opening];
    let mut sites: Vec<(usize, usize, usize, usize)> = vec![];
    for hit in finditer(&guard, clean, part.opening, part.end) {
        let g = |k: usize| (hit[2 * k].unwrap(), hit[2 * k + 1].unwrap());
        let (gstart, gend) = g(2);
        let (sstart, send) = g(5);
        let test = &clean[g(3).0..g(3).1];
        let lhs = &clean[g(6).0..g(6).1];
        let rhs = &clean[g(7).0..g(7).1];
        let opens = clean[gstart..gend].iter().filter(|c| **c == '{').count();
        let closes = clean[gstart..gend].iter().filter(|c| **c == '}').count();
        if opens != closes || !register_test(test) || !literal(rhs) || !global_address(lhs, before) {
            continue;
        }
        sites.push((gstart, gend, sstart, send));
    }
    let build = |chosen: &[(usize, usize, usize, usize)]| -> Text {
        let edits: Vec<_> = chosen
            .iter()
            .map(|&(gstart, gend, sstart, send)| {
                let line = source[..gstart].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let indent = &source[line..gstart];
                let mut r = source[sstart..send].to_vec();
                if indent.iter().all(|c| c.is_whitespace()) {
                    r.push('\n');
                    r.extend_from_slice(indent);
                } else {
                    r.push(' ');
                }
                r.extend_from_slice(&source[gstart..gend]);
                (gstart, send, r)
            })
            .collect();
        edit(source, &edits)
    };
    let mut groups: Vec<Vec<_>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.clone());
    }
    groups.extend(sites.iter().map(|s| vec![*s]));
    let mut out: Vec<(Text, Text)> = vec![];
    for chosen in groups {
        let entry = (cs(FAMILY), build(&chosen));
        if entry.1 != source && !out.contains(&entry) {
            out.push(entry);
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
        "exit_guard_global_store_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"extern s16 D_8009D5B0;
extern s16 D_8009D5F8;
extern u16 D_8009D840;
void func_8004F8E8(void)
{
  u8 sp10;
  s32 var_s1;
  s32 byte_ready;
  u16 temp_v1;
  var_s1 = 0;
  do
  {
    byte_ready = (((s32) sp10) >> var_s1) & 1;
    *((s16 *) ((char *) (&D_8009D5F8) + var_s1 * 2)) = 0;
    if (byte_ready == 0) goto failed;
    *((s16 *) ((char *) (&D_8009D5B0) + var_s1 * 2)) = 0;
    temp_v1 = *((u16 *) ((char *) (&D_8009D840) + var_s1 * 4));
    if ((temp_v1 & 1) == 0) goto failed;
failed:
    var_s1 += 1;
  }
  while (var_s1 < 4);
}
"#;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_8004F8E8")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_the_global_clear_above_the_exit() {
        let out = run(SAVED);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(
            out[0].contains("= 0;\n    *((s16 *) ((char *) (&D_8009D5B0) + var_s1 * 2)) = 0;\n    if (byte_ready == 0) goto failed;\n    temp_v1"),
            "{}",
            out[0]
        );
    }

    #[test]
    fn indexed_global_and_braced_return() {
        let src = SAVED
            .replace("extern s16 D_8009D5B0;", "extern s16 tbl[];")
            .replace("*((s16 *) ((char *) (&D_8009D5B0) + var_s1 * 2)) = 0;", "tbl[var_s1] = -1;")
            .replace("if (byte_ready == 0) goto failed;", "if (byte_ready == 0) {\n      return;\n    }");
        let out = run(&src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("tbl[var_s1] = -1;\n    if (byte_ready == 0) {"), "{}", out[0]);
    }

    #[test]
    fn leaves_a_test_that_reads_memory_or_has_effects() {
        assert!(run(&SAVED.replace("if (byte_ready == 0)", "if (*(s16 *) &D_8009D5B0 == 0)")).is_empty());
        assert!(run(&SAVED.replace("if (byte_ready == 0)", "if (check(byte_ready) == 0)")).is_empty());
        assert!(run(&SAVED.replace("if (byte_ready == 0)", "if ((byte_ready = 1) == 0)")).is_empty());
    }

    #[test]
    fn leaves_a_value_that_is_not_a_literal_or_a_local_target() {
        assert!(run(&SAVED.replace("(&D_8009D5B0) + var_s1 * 2)) = 0;", "(&D_8009D5B0) + var_s1 * 2)) = temp_v1;")).is_empty());
        let local = SAVED.replace("*((s16 *) ((char *) (&D_8009D5B0) + var_s1 * 2)) = 0;", "buf[var_s1] = 0;");
        assert!(run(&local.replace("  u16 temp_v1;", "  u16 temp_v1;\n  s16 buf[4];")).is_empty());
    }
}
