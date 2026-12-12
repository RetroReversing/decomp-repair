//! loop_step_slide: a loop cursor's or index's step (`p++;`, `p += 0x10;`, `i--;`, `p = (char *)p + 8;`) slid inside
//! its loop body, across neighbouring statements that never name it, to the other places GCC could have scheduled it.
//!
//! In an N64 game built with SN64 GCC 2.8.1 `-O2` about 45 open functions differed only in where a loop's pointer
//! cursor or index was advanced: the target put the `addiu` in the delay slot of the `jal` it followed (the step
//! written right after a call), or at the bottom of the loop beside the branch, while m2c wrote it at the top of the
//! body or right after the cursor's last read. GCC 2.8.1 keeps a step roughly where the C wrote it, so the C has to
//! say where. `loop_tail_step_into_for` only moves a body's final step into a `for` header, `sink_loop_top_shift_to_bottom`
//! only moves shifts, and `loop_top_cursor_copy` only rewrites copies; none slid a step within the body.
//!
//! The move keeps the meaning: the step only crosses whole statements (at the body's own level) that never mention the
//! variable and that contain no `break`, `continue`, `return`, `goto` or label, and the variable must be a parameter
//! or a local declared in the function (so a call it crosses cannot read it). Children, in order: the step as low as it
//! can go (the loop bottom), as high as it can go (the loop top), and right after each call statement it can reach
//! (the delay-slot placement). Converting `arr[i]` to a moving cursor and back is `array_index_cursor`,
//! `pointer_walk_index` and `pointer_walk_to_index`; this family only places the step.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_step_slide",
    families: &["loop_step_slide"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "loop_step_slide";
const LIMIT: usize = 12;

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

/// The variable a step statement (without its `;`) changes, or `None`.
fn stepped(step: &str) -> Option<String> {
    let t = cs(step.trim());
    let forms = [
        format!(r"^({IDENT})\s*(?:\+\+|--)$"),
        format!(r"^(?:\+\+|--)\s*({IDENT})$"),
        format!(r"^({IDENT})\s*[-+]=\s*[^=;{{}},]+$"),
        format!(r"^({IDENT})\s*=\s*({IDENT})\s*[-+]\s*[^=;{{}},]+$"),
        format!(r"^({IDENT})\s*=\s*\([^()]*\)\s*({IDENT})\s*[-+]\s*[^=;{{}},]+$"),
    ];
    for (k, f) in forms.iter().enumerate() {
        if let Some(m) = re(f).search(&t, 0) {
            let name = st(&t[m[2].unwrap()..m[3].unwrap()]);
            if k >= 3 && st(&t[m[4].unwrap()..m[5].unwrap()]) != name {
                return None;
            }
            // the amount must not read the variable itself through anything but the base
            return Some(name);
        }
    }
    None
}

fn names(text: &str, var: &str) -> bool {
    re(&format!(r"\b{var}\b")).search(&cs(text), 0).is_some()
}

/// The top-level statements of `clean[lo..hi]` as `(start, end)`, `end` just past the `;` or `}` that ends each.
/// `None` when the body is not plain statements (a stray token, a `case`).
fn statements(clean: &[char], lo: usize, hi: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut k = lo;
    loop {
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        if k >= hi {
            return Some(out);
        }
        let start = k;
        let mut depth = 0i32;
        let mut end = None;
        while k < hi {
            let c = clean[k];
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' => depth -= 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        // `} else`, `} while (...);` continue the same statement
                        let mut n = k + 1;
                        while n < hi && clean[n].is_whitespace() {
                            n += 1;
                        }
                        let rest = st(&clean[n..hi.min(n + 6)]);
                        let cont = (rest.starts_with("else") && !rest[4..].starts_with(|c: char| c.is_alphanumeric() || c == '_'))
                            || (rest.starts_with("while") && !rest[5..].starts_with(|c: char| c.is_alphanumeric() || c == '_'));
                        if !cont {
                            end = Some(k + 1);
                            break;
                        }
                    }
                }
                ';' if depth == 0 => {
                    end = Some(k + 1);
                    break;
                }
                _ => {}
            }
            if depth < 0 {
                return None;
            }
            k += 1;
        }
        let end = end?;
        out.push((start, end));
        k = end;
    }
}

fn blocks_crossing(text: &str) -> bool {
    re(r"\b(?:break|continue|return|goto|case|default)\b").search(&cs(text), 0).is_some() || re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?:[^:]|$)")).search(&cs(text), 0).is_some()
}

/// A plain call statement (`f(...);`, `x = f(...);`), the place a delay-slot step follows.
fn is_call(text: &str) -> bool {
    re(&format!(r"^(?:[^;{{}}=]*?=\s*)?\(?\*?{IDENT}\)?\s*\([^;{{}}]*\)\s*;$")).search(&cs(text.trim()), 0).is_some()
        && re(r"^(?:if|while|for|switch|return|sizeof)\b").search(&cs(text.trim()), 0).is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let whole = st(&clean[..hi]);
    let mut out: Vec<(String, Text)> = vec![];
    let mut bodies = vec![];
    for m in re(r"\b(?:for|while)\s*\(").find_all(&clean[lo..hi]) {
        let open = lo + m[1].unwrap() - 1;
        let Some(close) = closing(clean, open, '(', ')') else { continue };
        let mut brace = close + 1;
        while brace < hi && clean[brace].is_whitespace() {
            brace += 1;
        }
        if brace < hi && clean[brace] == '{' {
            bodies.push(brace);
        }
    }
    for m in re(r"\bdo\s*\{").find_all(&clean[lo..hi]) {
        bodies.push(lo + m[1].unwrap() - 1);
    }
    bodies.sort();
    for brace in bodies {
        let Some(end) = closing(clean, brace, '{', '}') else { continue };
        let Some(stmts) = statements(clean, brace + 1, end) else { continue };
        for (s, &(a, b)) in stmts.iter().enumerate() {
            let text = st(&clean[a..b]);
            let Some(var) = stepped(&text[..text.len() - 1]) else { continue };
            // a parameter or a declared local, so no call can see it
            let decl = re(&format!(r"[\w\*\s]\*?\s*\b{var}\s*(?:\[[^\]]*\]\s*)?[;=,)]"));
            let declared = decl.search(&cs(&st(&clean[..part.opening])), 0).is_some()
                || re(&format!(r"(?:^|[;{{}}])\s*(?:const\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}[\s\*]+(?:{IDENT}\s*(?:=[^;]*)?,\s*\**)*\b{var}\b\s*(?:=[^;]*)?[,;]")).search(&cs(&st(&clean[lo..brace])), 0).is_some();
            if !declared || whole.contains(&format!("&{var}")) {
                continue;
            }
            let free = |k: usize| {
                let t = st(&clean[stmts[k].0..stmts[k].1]);
                !names(&t, &var) && !blocks_crossing(&t)
            };
            let mut top = s;
            while top > 0 && free(top - 1) {
                top -= 1;
            }
            let mut bottom = s;
            while bottom + 1 < stmts.len() && free(bottom + 1) {
                bottom += 1;
            }
            if top == bottom {
                continue;
            }
            // targets: index of the statement the step goes after (None: before the first)
            let mut targets: Vec<Option<usize>> = vec![];
            if bottom != s {
                targets.push(Some(bottom));
            }
            if top != s {
                targets.push(if top == 0 { None } else { Some(top - 1) });
            }
            for k in top..=bottom {
                if k != s && k + 1 != s && is_call(&st(&clean[stmts[k].0..stmts[k].1])) {
                    let t = Some(k);
                    if !targets.contains(&t) {
                        targets.push(t);
                    }
                }
            }
            if top < s && top > 0 && !targets.contains(&Some(top - 1)) {
                targets.push(Some(top - 1));
            }
            let ls = clean[..a].iter().rposition(|&c| c == '\n').map_or(a, |p| p + 1);
            let le = clean[b..].iter().position(|&c| c == '\n').map_or(b, |p| b + p + 1);
            let alone = clean[ls..a].iter().all(|c| c.is_whitespace()) && clean[b..le].iter().all(|c| c.is_whitespace());
            let indent = st(&source[ls..a]);
            let indent = if alone && indent.chars().all(char::is_whitespace) { indent } else { String::new() };
            let step = st(&source[a..b]);
            let cut = if alone { (ls, le, vec![]) } else { (a, b, vec![]) };
            for t in targets {
                let insert = match t {
                    Some(k) => {
                        let e = stmts[k].1;
                        (e, e, cs(&format!("\n{indent}{step}")))
                    }
                    None => {
                        let f = stmts[0].0;
                        let fl = clean[..f].iter().rposition(|&c| c == '\n').map_or(f, |p| p + 1);
                        if clean[fl..f].iter().all(|c| c.is_whitespace()) {
                            (fl, fl, cs(&format!("{indent}{step}\n")))
                        } else {
                            (f, f, cs(&format!("{step} ")))
                        }
                    }
                };
                let child = edit(source, &[cut.clone(), insert]);
                if child != source && !out.iter().any(|(_, c)| *c == child) {
                    out.push((FAMILY.to_string(), child));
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
        "loop_step_slide.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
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
    fn a_top_step_slides_to_the_bottom_and_after_the_call() {
        let src = "void f(Rec *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        h(p);\n        p++;\n        g(i);\n        k = 3;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k[0], "void f(Rec *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        h(p);\n        g(i);\n        k = 3;\n        p++;\n    }\n}\n");
        // right after the call: the delay-slot placement
        assert!(k.contains(&"void f(Rec *p, s32 n) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        h(p);\n        g(i);\n        p++;\n        k = 3;\n    }\n}\n".to_string()), "{k:?}");
    }

    #[test]
    fn a_bottom_step_rises_to_the_top() {
        let src = "void f(u8 *p, s32 n) {\n    while (n-- != 0) {\n        h(n);\n        x = 1;\n        p += 4;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k[0], "void f(u8 *p, s32 n) {\n    while (n-- != 0) {\n        p += 4;\n        h(n);\n        x = 1;\n    }\n}\n");
        assert!(k.iter().any(|t| t.contains("h(n);\n        p += 4;\n        x = 1;")), "{k:?}");
        // a do-while body and a local cursor
        let k = kids("void f(s32 n) {\n    s32 j = 0;\n\n    do {\n        j++;\n        h(n);\n    } while (--n);\n}\n");
        assert!(k.iter().any(|t| t.contains("h(n);\n        j++;\n    } while")), "{k:?}");
    }

    #[test]
    fn left_alone() {
        // a use between, a global, an address taken, a continue crossed
        assert!(kids("void f(u8 *p) {\n    for (;;) {\n        p++;\n        h(p);\n    }\n}\n").is_empty());
        assert!(kids("void f(void) {\n    for (;;) {\n        gP++;\n        h();\n    }\n}\n").is_empty());
        assert!(kids("void f(u8 *p) {\n    q = &p;\n    for (;;) {\n        p++;\n        h();\n    }\n}\n").is_empty());
        assert!(kids("void f(u8 *p) {\n    for (;;) {\n        p++;\n        if (h()) continue;\n    }\n}\n").is_empty());
        // an if/else is one statement, crossed whole
        let k = kids("void f(u8 *p) {\n    for (;;) {\n        p++;\n        if (a) { b(); } else { c(); }\n    }\n}\n");
        assert_eq!(k, vec!["void f(u8 *p) {\n    for (;;) {\n        if (a) { b(); } else { c(); }\n        p++;\n    }\n}\n".to_string()]);
    }
}
