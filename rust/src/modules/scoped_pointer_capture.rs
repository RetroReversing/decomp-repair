//! Rust-only repair: a pointer local captured in a scoped local (`{ T *m = p; ... m->x ... }`) over a run of lines
//! that read it and never assign it.
//!
//! Each read of a pointer the function keeps in a stack slot or a long-lived register is a reload or a use of that
//! long web; a block-scoped copy is a new short pseudo that cse can keep in one register over the run, and that
//! changes which loads are shared along a jump. In a 2,500-instruction N64 particle and display-list builder (SN GCC
//! 2.8.1 `-O2`) the texture block's reads of the current mesh pointer written through `{ s32 *m = sp130; ... }`, with
//! one arm still reading the slot, gave the target's load sharing (-305). Children: every read in the run through the
//! copy, and only the run's first and last line through it.
use super::body_line_support::{assigns, body, declared, fresh, has_ident, indent, replace_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scoped_pointer_capture",
    families: &["scoped_pointer_capture"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scoped_pointer_capture";
const LIMIT: usize = 48;
/// The longest run, in lines.
const SPAN: usize = 24;
type Text = Vec<char>;

/// Pointer locals of the body: `T *name;` lines.
fn pointers(b: &Body) -> Vec<(String, String)> {
    let mut out = vec![];
    for k in b.first..b.last {
        let t = b.lines[k].trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        if !decl.contains('*') || decl.contains('=') || decl.contains('(') || decl.contains('[') || decl.contains(',') {
            continue;
        }
        let name = decl.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("").to_string();
        if let Some((ty, false)) = declared(&b.lines[k..k + 1], &name) {
            if ty.ends_with('*') && !ty.starts_with("extern") {
                out.push((ty, name));
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for (ty, p) in pointers(&b) {
        for start in b.first..b.last {
            let first = &b.lines[start];
            let ft = first.trim();
            if !has_ident(first, &p) || assigns(first, &p) || ft.ends_with('{') || ft.starts_with('}') || !ft.ends_with(';') || declared(&b.lines[start..start + 1], &p).is_some() {
                continue;
            }
            let mut depth = 0;
            for end in start + 1..(start + SPAN).min(b.last) {
                let line = &b.lines[end];
                if assigns(line, &p) {
                    break;
                }
                let mut low = depth;
                for ch in line.chars() {
                    depth += match ch { '{' => 1, '}' => -1, _ => 0 };
                    low = low.min(depth);
                }
                if low < 0 {
                    break;
                }
                let closes = line.trim() == "}";
                if depth != 0 || !(has_ident(line, &p) || closes) || line.trim().ends_with('{') {
                    continue;
                }
                let Some(last_read) = (start..=end).rev().find(|&k| has_ident(&b.lines[k], &p)) else { continue };
                if last_read == start {
                    continue;
                }
                let m = fresh(&b.lines, "m");
                let ind = indent(first);
                let mut wraps = vec![];
                let mut all = b.lines.clone();
                for l in all.iter_mut().take(end + 1).skip(start) {
                    *l = replace_ident(l, &p, &m);
                }
                wraps.push(all);
                if (start + 1..last_read).any(|k| has_ident(&b.lines[k], &p)) {
                    let mut ends = b.lines.clone();
                    ends[start] = replace_ident(&b.lines[start], &p, &m);
                    ends[last_read] = replace_ident(&b.lines[last_read], &p, &m);
                    wraps.push(ends);
                }
                for mut lines in wraps {
                    lines.insert(end + 1, format!("{ind}}}"));
                    lines.insert(start, format!("{ind}{{ {ty}{}{m} = {p};", if ty.ends_with('*') { "" } else { " " }));
                    out.push((cs(FAMILY), Body::join(&lines)));
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scoped_pointer_capture.variants" => {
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
    fn captures_the_pointer_over_a_run() {
        let src = "void f(void) {\n    s32 *q;\n    s32 n;\n    q = g();\n    n = q[11];\n    if (n) {\n        h(q[1]);\n    } else {\n        h(q[10]);\n    }\n    q = q + 13;\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert_eq!(
            res,
            vec![
                "void f(void) {\n    s32 *q;\n    s32 n;\n    q = g();\n    { s32 *m = q;\n    n = m[11];\n    if (n) {\n        h(m[1]);\n    } else {\n        h(m[10]);\n    }\n    }\n    q = q + 13;\n}\n".to_string(),
                "void f(void) {\n    s32 *q;\n    s32 n;\n    q = g();\n    { s32 *m = q;\n    n = m[11];\n    if (n) {\n        h(q[1]);\n    } else {\n        h(m[10]);\n    }\n    }\n    q = q + 13;\n}\n".to_string(),
            ]
        );
    }

    #[test]
    fn stops_at_an_assignment() {
        let src = "void f(void) {\n    s32 *q;\n    h(q[1]);\n    q++;\n    h(q[2]);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
