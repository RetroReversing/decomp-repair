//! measured_cursor_loop_tail.py: a bottom-tested cursor loop recovered from a branch-likely boolean back edge. `rows` are
//! `(marker, target, candidate)` triples. `variants` answers `None` ("keep the Python") only when an offset literal is
//! larger than 128 bits (Python compares big ints).
use super::csource::{rfind_char, splitlines};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, int0, span, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "measured_cursor_loop_tail";
const REG: &str = r"\$\w+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn tail_re(cursor: &str, successor: &str) -> crate::pyre::Regex {
    re(&format!(
        r"\s*(?P<if>if\s*\(\s*\(\s*\(\s*{cursor}\s*<\s*(?P<node>{IDENT})\s*\)\s*&\s*\(\s*(?P=node)\s*<\s*{successor}\s*\)\s*\)\s*!=\s*1\s*\))\s*\{{(?P<step>\s*{cursor}\s*=\s*{successor}\s*;)\s*continue\s*;\s*\}}(?P<stores>(?:\s*(?:{cursor}|{successor}|(?P=node))\s*->\s*{IDENT}\s*=\s*(?:{cursor}|{successor}|(?P=node))\s*;){{2,6}}\s*break\s*;)\s*\}}\s*"
    ))
}

fn pointer_local(clean: &[char], opening: usize, end: usize, ident: &[char]) -> bool {
    let region = &clean[opening..end];
    let r = re(&format!(r"(?<=[;{{}}])\s*(?:struct\s+)?{IDENT}\s*\*\s*{}\s*;", st(ident)));
    let decls = finditer(&r, region, 0, region.len());
    if decls.len() != 1 {
        return false;
    }
    let prefix = &clean[opening..opening + decls[0][0].unwrap()];
    prefix.iter().filter(|&&c| c == '{').count() == prefix.iter().filter(|&&c| c == '}').count() + 1
}

/// Python `str.split()` then `' '.join`.
fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn contains_sub(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

/// `Err(())`: an offset beyond 128 bits.
fn capture_current_node(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Result<Option<Text>, ()> {
    if !rows.iter().any(|(mark, _, _)| mark.as_slice() != [' ']) {
        return Ok(None);
    }
    let target: Text = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect::<Vec<_>>().join(&'\n');
    let edge = re(&format!(
        r"move \$a0, (?P<reg>\$s[0-7])\njal (?P<callee>{IDENT})\nlw (?P=reg), (?P<offset>0x[0-9a-f]+|[1-9]\d*)\((?P=reg)\)\nbnez (?P=reg), [^\n]+\nmove \$a0, (?P=reg)"
    ));
    let Some(edge_m) = edge.search(&target, 0) else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let sig = re(&format!(r"\b{}\s*\(\s*void\s*\*\s*({IDENT})\s*\)\s*$", st(&escape(name))));
    let Some(sig_m) = sig.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let argument = st(group(&part.clean, &sig_m, 1));
    let callee = st(grp(&target, &edge_m, edge.names["callee"]).unwrap());
    let edge_offset = grp(&target, &edge_m, edge.names["offset"]).unwrap().to_vec();
    let body_text = slice(&part.clean, part.opening + 1, part.end);
    let b = re(&format!(
        r"(?:\s*void\s*\*\s*(?P<current>{IDENT})\s*;\s*void\s*\*\s*(?P<cursor>{IDENT})\s*;\s*(?P=cursor)\s*=\s*{argument}\s*;\s*if\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*\{{\s*if\s*\(\s*(?P=current)\s*\)\s*\{{\s*(?P=current)\s*=\s*(?P=cursor)\s*;\s*\}}\s*else\s*\{{\s*(?P=current)\s*=\s*(?P=cursor)\s*;\s*\}}\s*do\s*\{{\s*(?P=cursor)\s*=\s*\*\s*\(\s*\(\s*void\s*\*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P=cursor)\s*\)\s*\+\s*(?P<offset>0x[0-9a-fA-F]+|[1-9]\d*)\s*\)\s*\)\s*;\s*{callee}\s*\(\s*(?P=current)\s*\)\s*;\s*(?P=current)\s*=\s*(?P=cursor)\s*;\s*\}}\s*while\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*;\s*\}}\s*\}}\s*)\Z"
    ));
    let Some(bm) = b.match_at(body_text, 0) else { return Ok(None) };
    let current = grp(body_text, &bm, b.names["current"]).unwrap().to_vec();
    let cursor = grp(body_text, &bm, b.names["cursor"]).unwrap().to_vec();
    let boff = grp(body_text, &bm, b.names["offset"]).unwrap().to_vec();
    let arg_c = cs(&argument);
    if current == cursor || current == arg_c || cursor == arg_c {
        return Ok(None);
    }
    let (Ok(Some(x)), Ok(Some(y))) = (int0(&boff), int0(&edge_offset)) else { return Err(()) };
    if x != y {
        return Ok(None);
    }
    let define = re_m(&format!(
        r"^\s*#\s*define\s+(?:{}|{}|{argument}|{callee}|NULL)\b",
        st(&current),
        st(&cursor)
    ));
    if define.search(&part.clean, 0).is_some() {
        return Ok(None);
    }
    let (cur, off) = (st(&current), st(&boff));
    let rewritten = format!(
        "\n    if ({argument} != NULL) do {{\n        void *{cur} = {argument};\n        {argument} = *((void **)(((char *){argument}) + {off}));\n        {callee}({cur});\n    }} while ({argument} != NULL);\n"
    );
    let stop = super::wave5_l_util::rfind_in(&part.clean, '}', part.opening, part.end);
    let stop = if stop < 0 { usize::MAX } else { stop as usize };
    // Python: `clean.rfind('}', opening, end)`; -1 never happens (the body's own brace is in range)
    Ok(Some(edit(source, &[(part.opening + 1, stop, cs(&rewritten))])))
}

/// `variants(source, name, rows)`.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Result<Vec<(String, Text)>, ()> {
    if let Some(candidate) = capture_current_node(source, name, rows)? {
        return Ok(vec![("measured_linked_loop_current_node".to_string(), candidate)]);
    }
    if !contains_sub(source, "continue") || !rows.iter().any(|r| contains_sub(&r.1, "beql ")) {
        return Ok(vec![]);
    }
    let target: Text = rows.iter().filter(|r| !r.1.is_empty()).map(|r| squash(&r.1)).collect::<Vec<_>>().join(&'\n');
    let edge = re(&format!(
        r"and (?P<test>{REG}), {REG}, {REG}\nbeql (?P=test), \$zero, [^\n]+\nmove (?P<cursor>{REG}), (?!\$zero\b){REG}"
    ));
    if edge.search(&target, 0).is_none() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let entry = re(&format!(
        r"\bif\s*\(\s*(?P<cursor>{IDENT})\s*!=\s*(?P<null>NULL|0)\s*\)\s*\{{\s*(?P<loop>for\s*\(\s*;\s*;\s*\))\s*\{{\s*(?P<next>{IDENT})\s*=\s*(?P=cursor)\s*->\s*{IDENT}\s*;\s*if\s*\(\s*(?P=next)\s*==\s*(?P=null)\s*\)\s*\{{"
    ));
    let (g_cursor, g_null, g_loop, g_next) = (entry.names["cursor"], entry.names["null"], entry.names["loop"], entry.names["next"]);
    let clean = &part.clean;
    let guard_re = re(r"(?:^|[;}])\s*break\s*;\s*$");
    let jump_re = re(r"\b(?:goto|continue)\b");
    let mut result: Vec<(String, Text)> = vec![];
    for m in finditer(&entry, clean, part.opening + 1, part.end) {
        let start = m[1].unwrap() - 1;
        let Some(guard_end) = close(clean, start, '{', '}') else { continue };
        let guard = slice(clean, start + 1, guard_end - 1);
        let Some(stop) = guard_re.search(guard, 0) else { continue };
        let pre = &guard[..stop[1].unwrap()];
        if pre.iter().filter(|&&c| c == '{').count() != pre.iter().filter(|&&c| c == '}').count() || jump_re.search(guard, 0).is_some() {
            continue;
        }
        let (cursor, successor) = (grp(clean, &m, g_cursor).unwrap().to_vec(), grp(clean, &m, g_next).unwrap().to_vec());
        if cursor == successor || ![&cursor, &successor].iter().all(|x| pointer_local(clean, part.opening, part.end, x)) {
            continue;
        }
        let tr = tail_re(&st(&cursor), &st(&successor));
        let Some(tail) = tr.match_at(&clean[..part.end.min(clean.len())], guard_end) else { continue };
        let node = grp(clean, &tail, tr.names["node"]).unwrap().to_vec();
        if node == cursor || node == successor {
            continue;
        }
        let at = span(&tail, tr.names["if"]).0;
        let line_at = |p: usize| (rfind_char(source, '\n', p) + 1) as usize;
        let indent = &source[line_at(at)..at];
        let loop_span = span(&m, g_loop);
        let loop_indent = &source[line_at(loop_span.0)..loop_span.0];
        if indent.is_empty() || !strip(indent).is_empty() || !indent.starts_with(loop_indent) {
            continue;
        }
        let nested_indent = &indent[loop_indent.len()..];
        if nested_indent.is_empty() {
            continue;
        }
        let null = st(grp(clean, &m, g_null).unwrap());
        let (cur_s, node_s, succ_s) = (st(&cursor), st(&node), st(&successor));
        let step = {
            let (a, b) = span(&tail, tr.names["step"]);
            st(&source[a..b])
        };
        let stores_span = span(&tail, tr.names["stores"]);
        let stores_all = strip(&source[stores_span.0..stores_span.1]);
        let stores: Vec<String> = splitlines(stores_all).iter().map(|l| format!("{}{}{}", st(indent), st(nested_indent), st(strip(l)))).collect();
        let (ind, lind) = (st(indent), st(loop_indent));
        let replacement = format!(
            "if ((u8)(({cur_s} < {node_s}) & ({node_s} < {succ_s})) == 0) {{{step}\n{ind}}} else {{\n{}\n{ind}}}\n{lind}}} while ({cur_s} != {null});",
            stores.join("\n")
        );
        let matched = slice(clean, tail[0].unwrap(), tail[1].unwrap());
        let mut trimmed = matched.len();
        while trimmed > 0 && py_isspace(matched[trimmed - 1]) {
            trimmed -= 1;
        }
        let stop_at = tail[0].unwrap() + trimmed;
        let _ = slice_from;
        result.push((FAMILY.to_string(), edit(source, &[(loop_span.0, loop_span.1, cs("do")), (at, stop_at, cs(&replacement))])));
    }
    result.truncate(4);
    Ok(result)
}

fn rows_arg(a: &str) -> Vec<(Text, Text, Text)> {
    use super::fmt::*;
    let none = |x: &str| if x == "none" { vec![] } else { text(x) };
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), none(p[1]), none(p[2]))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_cursor_loop_tail.variants" => {
            Some(match variants(&text(a[0]), &text(a[1]), &rows_arg(a[2])) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}
