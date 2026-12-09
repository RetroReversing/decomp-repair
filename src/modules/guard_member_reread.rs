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
//! keeps the old form), or every other mention belongs to a web of its own.
//!
//! Other webs: m2c reuses one local for every loop that walks the same list (`p = list->parts[i]; if (p != NULL)` in
//! two `switch` arms and again in a cleanup loop, SN64 GCC 2.8.1 `-O2 -mfp64`, a 561-instruction N64 effect update).
//! Each of the three guards needed the reread (the target's `lw $a0, 0x30($s2); beqz $a0; ..; move $s0, $a0`), but the
//! shared name kept the family from offering any of them. A mention outside the guarded block is allowed when the
//! value it reads comes from another assignment: the nearest plain assignment textually before it is not this one,
//! stands at a statement start in a block that encloses the read, and lies inside every loop the read lies in (so no
//! back edge brings this guard's value round). Besides one child per guard, the family offers every such guard
//! rewritten at once (the three guards above were each better alone, so the chain finds them too; the joint child
//! saves the steps).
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

/// Where the declarations that open a block (`{` at `open_end - 1`) end: the end of the last one, or `open_end`.
fn declarations_end(clean: &[char], open_end: usize, close: usize) -> usize {
    let decl = re(r"\s*(?:(?:const|volatile|unsigned|signed|struct|union|enum|register|static)\s+)*([A-Za-z_]\w*)[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)*(?:=[^;{}]*)?;");
    let mut at = open_end;
    while let Some(m) = decl.search(&clean[..close], at) {
        if m[0].unwrap() != at {
            break;
        }
        let first = st(&clean[m[2].unwrap()..m[3].unwrap()]);
        if matches!(first.as_str(), "return" | "goto" | "case" | "else" | "do" | "break" | "continue") {
            break;
        }
        at = m[1].unwrap();
    }
    at
}

/// Is the mention at `at` (of a local `len` characters long) a plain assignment `x = ...` at a statement start?
fn plain_set(clean: &[char], at: usize, len: usize) -> bool {
    let mut q = at + len;
    while q < clean.len() && clean[q].is_whitespace() {
        q += 1;
    }
    if q + 1 >= clean.len() || clean[q] != '=' || clean[q + 1] == '=' {
        return false;
    }
    let mut b = at;
    while b > 0 && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    b == 0 || matches!(clean[b - 1], ';' | '{' | '}')
}

/// The innermost `{` that encloses `at` (None: none after `lo`).
fn enclosing_open(clean: &[char], lo: usize, at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut q = at;
    while q > lo {
        q -= 1;
        match clean[q] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(q),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn matching_paren(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for q in open..clean.len() {
        match clean[q] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(q);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_space(clean: &[char], mut q: usize) -> usize {
    while q < clean.len() && clean[q].is_whitespace() {
        q += 1;
    }
    q
}

/// The spans of the loops between `lo` and `hi`: from the keyword to the end of the body (a `do` loop's test included).
fn loop_spans(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for kw in ["for", "while", "do"] {
        let find = re(&format!(r"(?<![\w]){kw}(?![\w])"));
        for h in find.find_all(&clean[..hi]) {
            let start = h[0].unwrap();
            if start < lo {
                continue;
            }
            let mut q = skip_space(clean, h[1].unwrap());
            if kw != "do" {
                if q >= hi || clean[q] != '(' {
                    continue;
                }
                let Some(shut) = matching_paren(clean, q) else { continue };
                q = skip_space(clean, shut + 1);
                if q >= hi || clean[q] == ';' {
                    continue; // a do loop's test, or an empty body
                }
            }
            let end = if q < hi && clean[q] == '{' {
                let Some(body_end) = closing(clean, q) else { continue };
                if kw == "do" {
                    clean[body_end..hi].iter().position(|&c| c == ';').map_or(body_end, |d| body_end + d)
                } else {
                    body_end
                }
            } else {
                clean[q..hi].iter().position(|&c| c == ';').map_or(hi, |d| q + d)
            };
            out.push((start, end));
        }
    }
    out
}

/// Every mention of the local outside the guarded block reads a value another assignment made (see the module's
/// documentation): its own web, never the guard's.
fn other_webs(clean: &[char], lo: usize, hi: usize, local: &str, mentions: &[usize], outside: &[usize], set_at: usize) -> bool {
    let len = local.chars().count();
    let loops = loop_spans(clean, lo, hi);
    let sets: Vec<usize> = mentions.iter().copied().filter(|&p| p == set_at || plain_set(clean, p, len)).collect();
    outside.iter().all(|&m| {
        if sets.contains(&m) {
            return true; // a web of its own starts here
        }
        let Some(&a) = sets.iter().filter(|&&a| a < m).max() else { return false };
        if a == set_at {
            return false;
        }
        let Some(block) = enclosing_open(clean, lo, a) else { return false };
        let encloses = closing(clean, block).is_some_and(|end| block < m && m < end);
        let in_loops = loops.iter().filter(|&&(s, e)| s < m && m < e).all(|&(s, e)| s < a && a < e);
        encloses && in_loops
    })
}

fn singles(source: &[char], name: &[char]) -> Vec<(String, Text)> {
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
        let mentions: Vec<usize> = word.find_all(&clean[..hi]).iter().map(|h| h[0].unwrap()).filter(|&p| p >= lo).collect();
        let outside: Vec<usize> = mentions
            .iter()
            .copied()
            .filter(|&p| {
                p != set_at && !(open < p && p < close) && !decl_span.is_some_and(|(a, b)| a <= p && p < b) && p != test_at
            })
            .collect();
        if !outside.is_empty() && !other_webs(clean, lo, hi, &local, &mentions, &outside, set_at) {
            continue;
        }
        let la = line_start(clean, set_at as isize).unwrap_or(set_at);
        let indent = st(&source[la..set_at]);
        let inner = st(&source[m[14].unwrap()..m[15].unwrap()]);
        let body_indent = if indent.chars().all(char::is_whitespace) { format!("{indent}  ") } else { "  ".to_string() };
        let test = if m[8].is_some() { format!("{expr} != {}", st(&source[m[10].unwrap()..m[11].unwrap()])) } else { expr.clone() };
        // after the block's own declarations (C89: `{ f32 f; p = E; ..`), at their indent
        let after = declarations_end(clean, m[1].unwrap(), close);
        let child = if after == m[1].unwrap() {
            let replacement = format!("if ({test}){inner}{{\n{body_indent}{local} = {expr};");
            edit(source, &[(set_at, m[1].unwrap(), cs(&replacement))])
        } else {
            let line = line_start(clean, after as isize - 1).unwrap_or(after);
            let decl_indent: String = source[line..after].iter().take_while(|c| c.is_whitespace()).collect();
            let head = format!("if ({test}){inner}{{");
            let set = format!("\n{decl_indent}{local} = {expr};");
            edit(source, &[(set_at, m[1].unwrap(), cs(&head)), (after, after, cs(&set))])
        };
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = singles(source, name);
    if out.len() >= 2 {
        // every guard at once: rewrite the first one left until none is
        let mut joint = source.to_vec();
        for _ in 0..2 * LIMIT {
            let Some((_, next)) = singles(&joint, name).into_iter().next() else { break };
            joint = next;
        }
        if joint != source && !out.iter().any(|(_, t)| *t == joint) {
            out.push((FAMILY.to_string(), joint));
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
    fn a_local_shared_by_several_loops_has_a_web_per_guard() {
        let src = "void func(Obj *o, s32 k) {\n  Part *p;\n  u32 i;\n  switch (k) {\n  case 0:\n    for (i = 0; i < 10; i++) {\n      p = o->parts[i];\n      if (p != NULL) {\n        p->a = 1;\n        g(p);\n      }\n    }\n    break;\n  case 1:\n    for (i = 0; i < 10; i++) {\n      p = o->parts[i];\n      if (p != NULL) {\n        h(p);\n      }\n    }\n    break;\n  }\n  for (i = 0; i < 10; i++) {\n    p = o->parts[i];\n    if (p != NULL) {\n      g(p);\n    }\n  }\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 4, "{got:#?}");
        assert!(got[0].contains("      if (o->parts[i] != NULL) {\n        p = o->parts[i];\n        p->a = 1;"), "{}", got[0]);
        assert_eq!(got[0].matches("if (o->parts[i] != NULL)").count(), 1);
        let joint = &got[3];
        assert_eq!(joint.matches("if (o->parts[i] != NULL)").count(), 3, "{joint}");
        assert!(!joint.contains("if (p != NULL)"), "{joint}");
    }

    #[test]
    fn the_guards_value_read_later_keeps_it() {
        // read after the loop: the last iteration's value
        assert!(kids("void func(Obj *o) {\n  Part *p;\n  u32 i;\n  p = o->first;\n  for (i = 0; i < 10; i++) {\n    p = o->parts[i];\n    if (p != NULL) {\n      g(p);\n    }\n  }\n  h(p);\n}\n").is_empty());
        // read at the top of the loop before the guard's assignment: the previous iteration's value
        assert!(kids("void func(Obj *o) {\n  Part *p;\n  u32 i;\n  p = o->first;\n  for (i = 0; i < 10; i++) {\n    h(p);\n    p = o->parts[i];\n    if (p != NULL) {\n      g(p);\n    }\n  }\n}\n").is_empty());
        // another web set only under a condition
        assert!(kids("void func(Obj *o, s32 c) {\n  Part *p;\n  p = o->parts[0];\n  if (p != NULL) {\n    g(p);\n  }\n  if (c) p = o->first;\n  h(p);\n}\n").is_empty());
    }

    #[test]
    fn the_read_goes_after_the_blocks_declarations() {
        let src = "void func(Obj *o) {\n  Part *p;\n  p = o->parts[1];\n  if (p != NULL) {\n    f32 f;\n    f = g(p);\n    p->a = f;\n  }\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("  if (o->parts[1] != NULL) {\n    f32 f;\n    p = o->parts[1];\n    f = g(p);"), "{}", got[0]);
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
