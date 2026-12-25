//! Rust-only repair: one assignment of a temporary that the function assigns in several places given a local of its
//! own, from that assignment to the end of its run (the next assignment at the same depth, or the end of the block).
//!
//! m2c names one register's values by the register (`temp_v1 = p->kind; if (temp_v1 == 0xC8 || ...)` and, far away,
//! `temp_v1 = p->kind; ...` again); the original had a variable per use. Sharing one local ties the two webs' copy
//! preferences and widens the local's life, so the allocator gives it another register. Splitting one run off as
//! `kindA = p->kind; if (kindA == 0xC8 || ...)` gave the target's `$v1` in a 2,500-instruction N64 particle and
//! display-list builder (SN GCC 2.8.1 `-O2 -mfp32`; two such splits, -1400 together with a block reshaped beside one).
//! The child is offered only when the old name is not read after the run before it is assigned again.
use super::body_line_support::{assigns, body, declared, delta, fresh, has_ident, indent, plain_assignment, replace_ident, Body};
use super::csource::{blank, unbraced_body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "reused_temp_own_local",
    families: &["reused_temp_own_local"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "reused_temp_own_local";
const LIMIT: usize = 48;
type Text = Vec<char>;

/// Locals declared one per line at the top of the body (`T name;`), with their line and type.
fn locals(b: &Body) -> Vec<(usize, String, String)> {
    let mut out = vec![];
    for k in b.first..b.last {
        let t = b.lines[k].trim();
        if t.is_empty() {
            continue;
        }
        let Some(decl) = t.strip_suffix(';') else { break };
        if decl.contains('=') || decl.contains('(') {
            break;
        }
        if decl.contains('[') || decl.contains(',') || decl.contains('{') {
            continue;
        }
        let name = decl.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("").to_string();
        if let Some((ty, false)) = declared(&b.lines[k..k + 1], &name) {
            out.push((k, ty, name));
        }
    }
    out
}

/// Line `k` is the unbraced body of a head above it: its assignment may not run, so it neither starts nor ends a run.
fn conditional(b: &Body, k: usize) -> bool {
    let above: Text = b.lines[..k].iter().flat_map(|l| l.chars().chain(std::iter::once('\n'))).collect();
    unbraced_body(&blank(&above), above.len())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for (decl_line, ty, v) in locals(&b) {
        let sets: Vec<usize> = (b.first..b.last).filter(|&k| plain_assignment(&b.lines[k], &v).is_some()).collect();
        if sets.len() < 2 {
            continue;
        }
        for &k in &sets {
            let Some(value) = plain_assignment(&b.lines[k], &v) else { continue };
            if has_ident(value, &v) || conditional(&b, k) {
                continue;
            }
            // The run: to the next assignment at the same depth, or until the enclosing block closes.
            let mut depth = 0;
            let mut end = b.last;
            let mut ok = true;
            for m in k + 1..b.last {
                let line = &b.lines[m];
                if depth == 0 && plain_assignment(line, &v).is_some() && !conditional(&b, m) {
                    end = m;
                    break;
                }
                if assigns(line, &v) {
                    ok = false;
                    break;
                }
                depth += delta(line);
                if depth < 0 {
                    end = m;
                    break;
                }
            }
            if !ok || end == k + 1 {
                continue;
            }
            // Read in the run, and not read after it before the next assignment.
            if !(k + 1..end).any(|m| has_ident(&b.lines[m], &v)) {
                continue;
            }
            if end < b.last && plain_assignment(&b.lines[end], &v).is_none() {
                let after = (end..b.last).find(|&m| has_ident(&b.lines[m], &v));
                if let Some(m) = after {
                    match plain_assignment(&b.lines[m], &v) {
                        Some(val) if !has_ident(val, &v) && !conditional(&b, m) => {}
                        _ => continue,
                    }
                }
            }
            let own = fresh(&b.lines, &format!("{v}_own"));
            let mut lines = b.lines.clone();
            for line in lines.iter_mut().take(end).skip(k) {
                *line = replace_ident(line, &v, &own);
            }
            lines.insert(decl_line + 1, format!("{}{ty} {own};", indent(&b.lines[decl_line])));
            out.push((cs(FAMILY), Body::join(&lines)));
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
        "reused_temp_own_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn splits_one_run_into_its_own_local() {
        let src = "void f(s32 *p) {\n    s32 t;\n    t = p[1];\n    if (t == 3) {\n        g(t);\n    }\n    t = p[2];\n    g(t);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert_eq!(
            res,
            vec![
                "void f(s32 *p) {\n    s32 t;\n    s32 t_own;\n    t_own = p[1];\n    if (t_own == 3) {\n        g(t_own);\n    }\n    t = p[2];\n    g(t);\n}\n".to_string(),
                "void f(s32 *p) {\n    s32 t;\n    s32 t_own;\n    t = p[1];\n    if (t == 3) {\n        g(t);\n    }\n    t_own = p[2];\n    g(t_own);\n}\n".to_string(),
            ]
        );
    }

    #[test]
    fn keeps_a_value_read_after_its_block() {
        let src = "void f(s32 *p) {\n    s32 t;\n    t = p[0];\n    if (p) {\n        t = p[1];\n        g(t);\n    }\n    g(t);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert!(res.is_empty(), "{res:?}");
    }

    fn run_all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 q) {\n    s32 a;\n    a = p;\n    g(a);\n    if (p)\n        a = q;\n    h(a);\n    a = 3;\n    g(a);\n}\n";
        let out = run_all(src);
        // `a = p` may still be what `h(a)` reads, and `a = q` alone is not
        assert!(out.iter().all(|t| t.contains("    a = p;\n    g(a);\n    if (p)\n        a = q;\n    h(a);\n")), "{out:?}");
        assert_eq!(run_all(&src.replace("    if (p)\n", "")).len(), 3);
    }
}
