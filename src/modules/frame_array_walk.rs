//! m2c's cursor over a local array beside a counter (`v = a; i = 0; do { t = *(f32 *)v; v += 4; i += 1; s += t * t; }
//! while (i < 3);`) as the indexed `for` loop.c made it from (1260 -> 0). The cursor's reads become `a[i]` and, in a
//! second child, the temporaries they pass through are written where they are used: with the temporaries kept the
//! loop scored 722. A rule can't rewrite an unknown number of uses inside a loop body.

use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_array_walk",
    families: &["frame_array_walk"],
    needs: &["source", "name"],
    order: 2005,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_array_walk";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `t = expr;` lines whose `t` is used only in this body, written into the later lines that read it.
fn folded(mut lines: Vec<String>, outside: &str) -> Vec<String> {
    let mut i = 0;
    while i < lines.len() {
        let line = cs(&lines[i]);
        let assign = re(&format!(r"^\s*({IDENT})\s*=(?!=)\s*([^;()]*(?:\[[^\]]*\])?[^;()]*);\s*$"));
        if let Some(m) = assign.match_at(&line, 0) {
            let (t, value) = (st(group(&line, &m, 1)), st(group(&line, &m, 2)));
            let word = re(&format!(r"(?<![\w.>]){t}\b"));
            let used_after = lines[i + 1..].iter().any(|l| word.search(&cs(l), 0).is_some());
            if used_after && finditer(&word, &cs(outside), 0, outside.len()).len() <= 1 {
                let compound = value.contains(' ');
                let written = if compound { format!("({value})") } else { value };
                for l in lines.iter_mut().skip(i + 1) {
                    let chars = cs(l);
                    let mut out = String::new();
                    let mut at = 0;
                    for u in finditer(&word, &chars, 0, chars.len()) {
                        out.push_str(&st(&chars[at..u[0].unwrap()]));
                        let alone = st(&chars[..u[0].unwrap()]).trim_end().ends_with("+=") && st(&chars[u[1].unwrap()..]).trim_start().starts_with(';');
                        out.push_str(if alone { written.trim_start_matches('(').trim_end_matches(')') } else { &written });
                        at = u[1].unwrap();
                    }
                    out.push_str(&st(&chars[at..]));
                    *l = out;
                }
                lines.remove(i);
                continue;
            }
        }
        i += 1;
    }
    lines
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let region = slice(clean, lo, hi);
    let head = re(r"\bdo\s*\{");
    let mut result = vec![];
    for m in finditer(&head, region, 0, region.len()) {
        let (Some(start), Some(open)) = (m[0].map(|a| lo + a), m[1].map(|b| lo + b - 1)) else { continue };
        let Some(end) = close(clean, open, '{', '}') else { continue };
        let test = re(&format!(r"^\s*while\s*\(\s*({IDENT})\s*<\s*([0-9]+|0x[0-9a-fA-F]+)\s*\)\s*;"));
        let after = slice(clean, end, hi);
        let Some(t) = test.match_at(after, 0) else { continue };
        let (counter, bound) = (st(group(after, &t, 1)), st(group(after, &t, 2)));
        let stop = end + t[1].unwrap();
        let body = slice(clean, open + 1, end - 1);
        if body.contains(&'{') {
            continue;
        }
        let mut lines: Vec<String> = st(body).split(';').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).map(|l| format!("{l};")).collect();
        let counted = re(&format!(r"^{counter}\s*(?:\+=\s*1|\+\+)\s*;$"));
        let Some(at) = lines.iter().position(|l| counted.match_at(&cs(l), 0).is_some()) else { continue };
        lines.remove(at);
        let stepped = re(&format!(r"^({IDENT})\s*\+=\s*(2|4)\s*;$"));
        let Some((at, cursor)) = lines.iter().enumerate().find_map(|(i, l)| {
            let l = cs(l);
            stepped.match_at(&l, 0).map(|s| (i, st(group(&l, &s, 1))))
        }) else {
            continue;
        };
        lines.remove(at);
        // `cursor = array;` and `counter = 0;` before the loop, each on its own line.
        let before = slice(clean, lo, start);
        let set = re_m(&format!(r"^[ \t]*{cursor}\s*=(?!=)\s*&?({IDENT})(?:\[0\])?\s*;[ \t]*\n"));
        let zero = re_m(&format!(r"^[ \t]*{counter}\s*=(?!=)\s*0\s*;[ \t]*\n"));
        let (Some(c), Some(z)) = (finditer(&set, before, 0, before.len()).pop(), finditer(&zero, before, 0, before.len()).pop()) else { continue };
        let array = st(group(before, &c, 1));
        if re_m(&format!(r"^[ \t]*{IDENT}\s+{array}\s*\[")).search(clean, 0).is_none() {
            continue;
        }
        let read = re(&format!(r"\*\s*(?:\(\s*{IDENT}\s*\*\s*\)\s*)?{cursor}\b"));
        let word = re(&format!(r"(?<![\w.>]){cursor}\b"));
        let joined = lines.join("\n");
        let reads = read.find_all(&cs(&joined)).len();
        // Declaration, set, step and the reads: nothing else may name the cursor.
        if reads == 0 || finditer(&word, clean, lo, hi).len() != reads + 3 {
            continue;
        }
        let element = format!("{array}[{counter}]");
        let lines: Vec<String> = lines
            .iter()
            .map(|l| {
                let chars = cs(l);
                let mut out = String::new();
                let mut at = 0;
                for u in read.find_all(&chars) {
                    out.push_str(&st(&chars[at..u[0].unwrap()]));
                    out.push_str(&element);
                    at = u[1].unwrap();
                }
                out.push_str(&st(&chars[at..]));
                out
            })
            .collect();
        let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent = st(&clean[line..start]);
        let without_loop = format!("{}{}", st(slice(clean, lo, start)), st(slice(clean, stop, hi)));
        for body in [folded(lines.clone(), &without_loop), lines] {
            let inner: String = body.iter().map(|l| format!("{indent}    {l}\n")).collect();
            let written = format!("for ({counter} = 0; {counter} < {bound}; {counter}++) {{\n{inner}{indent}}}");
            let mut cuts = [(lo + c[0].unwrap(), lo + c[1].unwrap()), (lo + z[0].unwrap(), lo + z[1].unwrap())];
            cuts.sort();
            let mut text = source[..cuts[0].0].to_vec();
            text.extend_from_slice(&source[cuts[0].1..cuts[1].0]);
            text.extend_from_slice(&source[cuts[1].1..start]);
            text.extend(cs(&written));
            text.extend_from_slice(&source[stop..]);
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_array_walk.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_beside_a_counter_becomes_an_indexed_for() {
        let out = variants(&cs("void f(void) {\n    f32 a[3];\n    char *v;\n    f32 t;\n    f32 t2;\n    s32 i;\n    f32 s;\n    i = 0;\n    s = 0.0f;\n    v = a;\n    do {\n        t = *(f32 *)v;\n        t2 = t * t;\n        v += 4;\n        i += 1;\n        s += t2;\n    } while (i < 3);\n    g(s);\n}\n"), &cs("f"));
        let text = st(&out[0].1);
        assert!(text.contains("s = 0.0f;\n    for (i = 0; i < 3; i++) {\n        s += a[i] * a[i];\n    }"), "{text}");
    }
}
