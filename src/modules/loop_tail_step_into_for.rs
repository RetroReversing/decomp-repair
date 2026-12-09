//! loop_tail_step_into_for: a `for` loop whose body ends by stepping a second variable (`for (i = 0; i < n; i++) {
//! ...; p++; }`), with that step moved into the header after the counter's (`for (i = 0; i < n; i++, p++)`) and before
//! it (`p++, i++`).
//!
//! The header's steps are expanded after the body's last statement, in the order written, so where the body's own
//! `p++` came before the header's `i++` the target stepped the counter first: a 714-instruction N64 model loader
//! (SN64 GCC 2.8.1 `-O2 -mfp64`) had `addiu $s1, $s1, 1; addiu $s0, $s0, 0x3c; lhu $v0, 2($s2); sltu` where the body's
//! `records++` gave `addiu $s0, ...; lhu; addiu $s1, ...` (2325 -> 2245, a 42-instruction region matching).
//! `for_step_order` and `for_increment_ptr_before_index` swap steps already in the header; none moved one there. A
//! body with `continue` is left alone (the moved step would then run on `continue` too).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_tail_step_into_for",
    families: &["loop_tail_step_into_for"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "loop_tail_step_into_for";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn closing(text: &[char], open: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in text.iter().enumerate().skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The top-level `;`-separated parts of a `for` header.
fn parts(header: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (vec![], String::new(), 0i32);
    for c in header.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur.trim().to_string());
    out
}

/// The variable a step statement changes (`p++`, `++p`, `p--`, `p += k`, `p -= k`, `p = p + k`), or `None`.
fn stepped(step: &str) -> Option<String> {
    let t = cs(step.trim());
    let forms = [
        format!(r"^({IDENT})\s*(?:\+\+|--)$"),
        format!(r"^(?:\+\+|--)\s*({IDENT})$"),
        format!(r"^({IDENT})\s*[-+]=\s*[^=;{{}},]+$"),
        format!(r"^({IDENT})\s*=\s*({IDENT})\s*[-+]\s*[^=;{{}},]+$"),
    ];
    for (k, f) in forms.iter().enumerate() {
        if let Some(m) = re(f).search(&t, 0) {
            let name = st(&t[m[2].unwrap()..m[3].unwrap()]);
            if k == 3 && st(&t[m[4].unwrap()..m[5].unwrap()]) != name {
                return None;
            }
            return Some(name);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let head = re(r"\bfor\s*\(");
    let mut out: Vec<(String, Text)> = vec![];
    for m in head.find_all(&clean[lo..hi]) {
        let open = lo + m[1].unwrap() - 1;
        let Some(close) = closing(clean, open, '(', ')') else { continue };
        let header = parts(&st(&clean[open + 1..close]));
        if header.len() != 3 {
            continue;
        }
        let mut brace = close + 1;
        while brace < hi && clean[brace].is_whitespace() {
            brace += 1;
        }
        if brace >= hi || clean[brace] != '{' {
            continue;
        }
        let Some(end) = closing(clean, brace, '{', '}') else { continue };
        let body = st(&clean[brace + 1..end]);
        if re(r"\bcontinue\b").search(&cs(&body), 0).is_some() {
            continue;
        }
        // the body's last statement: after the last `;`, `{` or `}` before its final `;`
        let trimmed = body.trim_end();
        if !trimmed.ends_with(';') {
            continue;
        }
        let without = &trimmed[..trimmed.len() - 1];
        let from = without.rfind(|c| c == ';' || c == '{' || c == '}').map_or(0, |k| k + 1);
        let last = without[from..].trim().to_string();
        let Some(var) = stepped(&last) else { continue };
        if stepped(&header[2]).as_deref() == Some(var.as_str()) {
            continue;
        }
        // where the statement starts and ends in the source, with the line it sits on
        let body_start = brace + 1;
        let stmt_start = body_start + without[..from].chars().count() + (without[from..].len() - without[from..].trim_start().len());
        let stmt_end = body_start + trimmed.chars().count();
        let line_start = clean[..stmt_start].iter().rposition(|&c| c == '\n').map_or(stmt_start, |p| p + 1);
        let line_end = clean[stmt_end..].iter().position(|&c| c == '\n').map_or(stmt_end, |p| stmt_end + p + 1);
        let only_on_line = clean[line_start..stmt_start].iter().all(|c| c.is_whitespace()) && clean[stmt_end..line_end].iter().all(|c| c.is_whitespace());
        let (cut_start, cut_end) = if only_on_line { (line_start, line_end) } else { (stmt_start, stmt_end) };
        let step = st(&source[stmt_start..stmt_end - 1]).trim().to_string();
        let third_at = {
            let raw: Vec<char> = source[open + 1..close].to_vec();
            let (mut depth, mut semis, mut at) = (0i32, 0, 0usize);
            for (k, &c) in raw.iter().enumerate() {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ';' if depth == 0 => {
                        semis += 1;
                        if semis == 2 {
                            at = k + 1;
                        }
                    }
                    _ => {}
                }
            }
            at
        };
        let current = st(&source[open + 1 + third_at..close]).trim().to_string();
        let mut steps = vec![];
        if current.is_empty() {
            steps.push(step.clone());
        } else {
            steps.push(format!("{current}, {step}"));
            steps.push(format!("{step}, {current}"));
        }
        for new_step in steps {
            let replacement = format!(" {new_step}");
            let child = edit(source, &[(open + 1 + third_at, close, cs(&replacement)), (cut_start, cut_end, vec![])]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_tail_step_into_for.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_body_step_joins_the_header() {
        let k = kids("void f(Rec *r, s32 n) {\n    u32 i;\n\n    for (i = 0; i < n; i++)\n    {\n        r->a = g();\n        r++;\n    }\n}\n");
        assert_eq!(k.len(), 2, "{k:?}");
        assert_eq!(k[0], "void f(Rec *r, s32 n) {\n    u32 i;\n\n    for (i = 0; i < n; i++, r++)\n    {\n        r->a = g();\n    }\n}\n");
        assert!(k[1].contains("for (i = 0; i < n; r++, i++)"), "{}", k[1]);
    }

    #[test]
    fn an_empty_step_and_compound_steps() {
        let k = kids("void f(u8 *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n;)\n    {\n        h(p);\n        i++;\n    }\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("for (i = 0; i < n; i++)\n    {\n        h(p);\n    }"), "{}", k[0]);
        let k = kids("void f(u8 *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        h(p);\n        p += 12;\n    }\n}\n");
        assert!(k[0].contains("for (i = 0; i < n; i++, p += 12)"), "{k:?}");
    }

    #[test]
    fn left_alone() {
        // a body with continue; not a step; no braces
        assert!(kids("void f(Rec *r, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        if (g()) continue;\n        r++;\n    }\n}\n").is_empty());
        assert!(kids("void f(Rec *r, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        g(r);\n    }\n}\n").is_empty());
        assert!(kids("void f(Rec *r, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++)\n        r++;\n}\n").is_empty());
    }
}
