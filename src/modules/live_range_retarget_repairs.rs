//! live_range_retarget_repairs.py: one short live range of a local given to another local that is free there.
//! Texts are `&[char]`, offsets code points. Complete.
use super::csource::unbraced_body;
use super::integer_repair_support::{locals_for, view};
use super::line_scan::{apply, lines, mentions, Line};
use super::pattern_repairs::{re, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "live_range_retarget";
const LIMIT: usize = 16;
const SPAN: usize = 5;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn assigns(text: &[char], name: &[char]) -> bool {
    re(&format!(r"\s*{}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)", esc(name))).match_at(text, 0).is_some()
}

fn leaves_block(region: &[Line]) -> bool {
    let mut depth = 0i64;
    for line in &region[1..] {
        for &c in line.stripped() {
            depth += match c { '{' => 1, '}' => -1, _ => 0 };
            if depth < 0 {
                return true;
            }
        }
    }
    false
}

fn joins_or_jumps(region: &[Line]) -> bool {
    let label = re(r"(?:case\s+[^:?]+|default|(?!default\b)[A-Za-z_]\w*)\s*:(?!:)");
    let goto = re(r"(?<![\w.>])goto\b");
    region[1..].iter().any(|l| label.match_at(l.stripped(), 0).is_some()) || region.iter().any(|l| goto.search(l.stripped(), 0).is_some())
}

fn after_first_eq(t: &[char]) -> &[char] {
    let p = t.iter().position(|&c| c == '=').map_or(t.len(), |p| p + 1);
    &t[p.min(t.len())..]
}

/// The line is the whole body of an unbraced `if`, `else` or loop: what it assigns is assigned only when that runs.
fn conditional(clean: &[char], line: &Line) -> bool {
    unbraced_body(clean, line.start + line.indent().len())
}

fn dead_after(clean: &[char], body: &[Line], start: usize, stop: usize, var: &[char]) -> bool {
    let goto = re(r"(?<![\w.>])goto\b");
    let plain_re = re(&format!(r"{}\s*=(?!=)", esc(var)));
    let (mut depth, mut kill): (i64, Option<i64>) = (0, None);
    for at in start + 1..body.len() {
        let text = body[at].stripped();
        if at > stop && goto.search(text, 0).is_some() {
            return false;
        }
        if at > stop && mentions(text, var) {
            let plain = plain_re.match_at(text, 0).is_some() && !mentions(after_first_eq(text), var) && !conditional(clean, &body[at]);
            if plain && depth <= 0 {
                return true;
            }
            if plain {
                kill = Some(kill.map_or(depth, |k| k.min(depth)));
            } else if kill.is_none() || depth < kill.unwrap() {
                return false;
            }
        }
        for &c in text {
            depth += match c { '{' => 1, '}' => -1, _ => 0 };
            if let Some(k) = kill {
                if depth < k {
                    kill = None;
                }
            }
        }
    }
    true
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let widths: [&str; 5] = ["s32", "u32", "int", "unsigned int", "unsigned"];
    let mut decls: Vec<Text> = vec![];
    for d in locals_for(&part) {
        let t: Vec<&[char]> = d.type_(&part).split(|&c| crate::scan::py_isspace(c)).filter(|p| !p.is_empty()).collect();
        let joined: Text = t.join(&' ');
        if widths.iter().any(|w| joined == cs(w)) {
            let n = d.name(&part).to_vec();
            if !decls.contains(&n) {
                decls.push(n);
            }
        }
    }
    if decls.len() < 2 {
        return vec![];
    }
    let body = lines(&part, source);
    let mut out: Vec<(usize, usize, Text, Text)> = vec![];
    for var in &decls {
        let start_re = re(&format!(r"{}\s*=(?!=)", esc(var)));
        let defs: Vec<usize> = (0..body.len())
            .filter(|&i| {
                let s = body[i].stripped();
                s.last() == Some(&';') && start_re.match_at(s, 0).is_some() && !mentions(after_first_eq(s), var) && !conditional(&part.clean, &body[i])
            })
            .collect();
        if defs.len() < 2 {
            continue;
        }
        for &i in &defs {
            let mut stop = i;
            for j in i + 1..body.len().min(i + 1 + SPAN + 8) {
                let text = body[j].stripped();
                if assigns(text, var) {
                    break;
                }
                if mentions(text, var) {
                    stop = j;
                }
            }
            if stop == i || stop - i > SPAN {
                continue;
            }
            let region = &body[i..=stop];
            let loopish = re(r"(?:while|do)\b");
            if region.iter().any(|l| loopish.match_at(l.stripped(), 0).is_some()) {
                continue;
            }
            if joins_or_jumps(region) || leaves_block(region) || !dead_after(&part.clean, &body, i, stop, var) {
                continue;
            }
            for other in &decls {
                if other == var || region.iter().any(|l| mentions(l.stripped(), other)) {
                    continue;
                }
                let after = (stop + 1..body.len()).find(|&k| mentions(body[k].stripped(), other));
                let Some(after) = after else { continue };
                if !assigns(body[after].stripped(), other) || conditional(&part.clean, &body[after]) {
                    continue;
                }
                let pat = re(&format!(r"(?<![\w.>]){}\b", esc(var)));
                let mut edits: Vec<Edit> = vec![];
                for line in region {
                    for m in pat.find_all(&line.text) {
                        edits.push((line.start + m[0].unwrap(), line.start + m[1].unwrap(), other.clone()));
                    }
                }
                out.push((after - stop, i, other.clone(), apply(source, &edits)));
            }
        }
    }
    out.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    out.into_iter().take(LIMIT).filter(|o| o.3 != source).map(|o| (FAMILY.to_string(), o.3)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "live_range_retarget_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(tail: &str) -> Vec<String> {
        let source = format!("void f(s32 p) {{\n    s32 a;\n    s32 b;\n    a = p * 3;\n    g(a);\n{tail}    g(a + b);\n}}\n");
        variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_value_replaced_only_under_an_unbraced_if_is_still_live() {
        let moved = "    b = p * 3;\n    g(b);\n";
        assert!(children("    a = p;\n    b = 1;\n").iter().any(|s| s.contains(moved)));
        // `a` keeps the first value when the test fails, and so does `b` in the second
        assert!(children("    if (p)\n        a = p;\n    b = 1;\n").iter().all(|s| !s.contains(moved)));
        assert!(children("    a = p;\n    if (p)\n        b = 1;\n").iter().all(|s| !s.contains(moved)));
    }
}
