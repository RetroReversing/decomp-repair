//! guard_member_reread: a local read from a field and tested at once (`p = obj->state; if (p != NULL) { .. p .. }`),
//! written as the test of the field itself with the local set inside the guarded block
//! (`if (obj->state != NULL) { p = obj->state; .. p .. }`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner, 230 -> 115): the target loads the field into
//! `$v0`, branches on it and copies it to `$s7` inside the block (`lw $v0, 0x20($a0); beqz $v0; ..; move $s7, $v0`):
//! the read the test makes is a pseudo of its own, which cse gives to the block's later read of the same field, and the
//! variable the block keeps across calls is a second pseudo set by that copy. m2c's single local set before the `if` is
//! one pseudo, loaded straight into the saved register, and the copy is gone.
//!
//! Offered for `t = EXPR; if (t != NULL|0) {` and `if (t) {` where EXPR reads a field or an element (`->`, `.`, `[`),
//! makes no call and changes nothing, and `t` is mentioned nowhere but in the guarded block (an `else` that reads it
//! keeps the old form).
use super::arm_block_support::line_start;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_member_reread",
    families: &["guard_member_reread"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "guard_member_reread";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn closing(clean: &[char], open: usize) -> Option<usize> {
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

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let guard = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*([^;=]*?)\s*;(\s*)if\s*\(\s*(?:({IDENT})\s*!=\s*(NULL|0|\(\s*void\s*\*\s*\)\s*0)|({IDENT}))\s*\)(\s*)\{{"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    let mut at = lo;
    while let Some(m) = guard.search(&clean[..hi], at) {
        at = m[1].unwrap();
        let local = st(&clean[m[2].unwrap()..m[3].unwrap()]);
        let (tested, test_at) = if let Some(a) = m[8] {
            (st(&clean[a..m[9].unwrap()]), a)
        } else if let Some(a) = m[12] {
            (st(&clean[a..m[13].unwrap()]), a)
        } else {
            continue;
        };
        let expr = st(&source[m[4].unwrap()..m[5].unwrap()]);
        if tested != local || !(expr.contains("->") || expr.contains('.') || expr.contains('[')) {
            continue;
        }
        if re(&format!(r"{IDENT}\s*\(")).search(&cs(&expr), 0).is_some() || expr.contains("++") || expr.contains("--") {
            continue;
        }
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        if word.search(&cs(&expr), 0).is_some() {
            continue;
        }
        let open = m[1].unwrap() - 1;
        let Some(close) = closing(clean, open) else { continue };
        let set_at = m[2].unwrap();
        // every other mention of the local lies inside the guarded block (or is its declaration)
        let decl = re(&format!(r"[A-Za-z_][\w \t]*[ \t*]+{local}[ \t]*;"));
        let decl_span = decl.search(&clean[..hi], lo).map(|d| (d[0].unwrap(), d[1].unwrap()));
        let outside = word.find_all(&clean[..hi]).iter().map(|h| h[0].unwrap()).filter(|&p| p >= lo).any(|p| {
            p != set_at && !(open < p && p < close) && !decl_span.is_some_and(|(a, b)| a <= p && p < b) && p != test_at
        });
        if outside {
            continue;
        }
        let la = line_start(clean, set_at as isize).unwrap_or(set_at);
        let indent = st(&source[la..set_at]);
        let inner = st(&source[m[14].unwrap()..m[15].unwrap()]);
        let body_indent = if indent.chars().all(char::is_whitespace) { format!("{indent}  ") } else { "  ".to_string() };
        let test = if m[8].is_some() { format!("{expr} != {}", st(&source[m[10].unwrap()..m[11].unwrap()])) } else { expr.clone() };
        let replacement = format!("if ({test}){inner}{{\n{body_indent}{local} = {expr};");
        let child = edit(source, &[(set_at, m[1].unwrap(), cs(&replacement))]);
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
        "guard_member_reread.variants" => {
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
    fn the_field_is_tested_and_read_again_in_the_block() {
        let src = "void func(Obj *obj) {\n  State *p;\n  p = obj->state;\n  if (p != NULL)\n  {\n    g(p);\n    p->n += 1;\n  }\n  else\n  {\n    h(obj->a);\n  }\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("  if (obj->state != NULL)\n  {\n    p = obj->state;\n    g(p);"), "{}", got[0]);
        assert_eq!(got[0].matches("p = obj->state;").count(), 1);
    }

    #[test]
    fn left_alone() {
        // the else reads the local
        assert!(kids("void func(Obj *obj) {\n  State *p;\n  p = obj->state;\n  if (p != NULL) {\n    g(p);\n  } else {\n    h(p);\n  }\n}\n").is_empty());
        // read after the block
        assert!(kids("void func(Obj *obj) {\n  State *p;\n  p = obj->state;\n  if (p != NULL) {\n    g(p);\n  }\n  h(p);\n}\n").is_empty());
        // a call, not a field read
        assert!(kids("void func(Obj *obj) {\n  State *p;\n  p = find(obj);\n  if (p != NULL) {\n    g(p);\n  }\n}\n").is_empty());
    }
}
