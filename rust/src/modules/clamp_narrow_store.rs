//! clamp_narrow_store.py: `t = E; if (t < 0) t = 0; else if (t >= 256) t = 255; dst = t;` as a conditional expression
//! into a new `u8` local. Complete for every argument.
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, finditer, re, slice, Edit};
use super::wave3_m_util::{rfind_ch, strip};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "clamp_narrow_store";
const LIMIT: usize = 4;
const WIDE: [&str; 9] = ["s32", "u32", "int", "unsigned", "unsigned int", "signed int", "s16", "u16", "short"];
const WIDE2: &str = "unsigned short";
const CAST: &str = r"\(\s*(?:u8|unsigned\s+char)\s*\)\s*";
const WRITE: &str = r"\s*=(?!=)";

fn collapse(t: &[char]) -> String {
    // re.sub(r'\s+', ' ', t)
    let mut out = String::new();
    let mut in_ws = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `_declaration`: (span of the match inside `clean[opening+1:end]`, normalised type).
fn declaration(part: &View, name: &[char]) -> Option<((usize, usize), String)> {
    let region = slice(&part.clean, part.opening + 1, part.end);
    let n: String = escape(name).iter().collect();
    let r = re(&format!(r"\b({INTEGER})\s+(?:{IDENT}\s*,\s*)*{n}\b(?:\s*=[^;]*)?(?:\s*,[^;]*)?;"));
    let m = r.search(region, 0)?;
    Some(((m[0].unwrap(), m[1].unwrap()), collapse(&region[m[2].unwrap()..m[3].unwrap()])))
}

/// `_names`: occurrences of the local `name` that are not members.
fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let n: String = escape(name).iter().collect();
    let member = re(r"(?:->|\.)\s*$");
    re(&format!(r"\b{n}\b"))
        .find_all(text)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| member.search(&text[..s], 0).is_none())
        .collect()
}

fn fresh(part: &View) -> Option<&'static str> {
    let region = slice(&part.clean, part.opening, part.end);
    let taken: Vec<Text> = re(IDENT).find_all(region).into_iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    ["clamped", "clamped_byte", "byte_clamp"].into_iter().find(|c| !taken.contains(&cs(c)))
}

fn operand(expr: &[char]) -> Text {
    let e = strip(expr);
    if !e.is_empty() && super::wave3_m_util::fullmatch(&[&cs(r"[\w.>\s+*-]+")], 0, e).is_some() {
        e.to_vec()
    } else {
        let mut t = vec!['('];
        t.extend_from_slice(e);
        t.push(')');
        t
    }
}

fn enclosing(text: &[char], position: usize, low: usize, high: usize) -> (usize, usize) {
    let mut stack: Vec<usize> = vec![];
    for (k, &c) in slice(text, low, position).iter().enumerate() {
        if c == '{' {
            stack.push(low + k);
        } else if c == '}' {
            stack.pop();
        }
    }
    match stack.last() {
        None => (low, high),
        Some(&s) => (s, close(text, s, '{', '}').filter(|&e| e != 0).unwrap_or(high)),
    }
}

fn indent(source: &[char], position: usize) -> Text {
    let line = rfind_ch(source, '\n', 0, position).map_or(0, |p| p + 1);
    slice(source, line, position).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn children(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result = vec![];
    let start = part.opening + 1;
    let block = re(&format!(
        r"((({IDENT})\s*=\s*([^;{{}}=][^;{{}}]*?)\s*;)\s*if\s*\(\s*\3\s*<\s*0\s*\)\s*(?:\{{\s*)?\3\s*=\s*0\s*;\s*(?:\}}\s*)?else\s+if\s*\(\s*\3\s*(?:>=\s*256|>\s*255)\s*\)\s*(?:\{{\s*)?\3\s*=\s*255\s*;\s*(?:\}}\s*)?(([^;={{}}\n]+?)\s*=\s*\3\s*;))"
    ));
    // groups: 1 whole, 2 head, 3 t, 4 expr, 5 store, 6 dst (the pattern is written without names, numbered as the Python's)
    for hit in finditer(&block, clean, start, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let (t, expr, dst) = (g(3), strip(g(4)), strip(g(6)));
        let Some((decl, ty)) = declaration(&part, t) else { continue };
        let wide = WIDE.contains(&ty.as_str()) || ty == WIDE2;
        let dst_plain: Text = {
            let mut o = vec![];
            let mut i = 0;
            while i < dst.len() {
                if dst[i] == '-' && i + 1 < dst.len() && dst[i + 1] == '>' {
                    i += 2;
                } else {
                    o.push(dst[i]);
                    i += 1;
                }
            }
            o
        };
        if !wide || super::pattern_repairs::contains(dst, "==") || re(r"[<>!]=?").search(&dst_plain, 0).is_some() {
            continue;
        }
        if !names(expr, t).is_empty() || re(&format!(r"{IDENT}\s*\(|\+\+|--|[^=!<>]=[^=]")).search(expr, 0).is_some() {
            continue;
        }
        let Some(fresh) = fresh(&part) else { continue };
        let before = slice(clean, start, hs);
        let after = slice(clean, he, part.end);
        let span = (start + decl.0, start + decl.1);
        let write = re(WRITE);
        if names(before, t).iter().any(|&(s, e)| !(span.0 <= start + s && start + s < span.1) && write.match_at(&before[e..], 0).is_none()) {
            continue;
        }
        let (mut bad, mut casts, mut writes): (bool, Vec<(usize, usize)>, Vec<(usize, usize)>) = (false, vec![], vec![]);
        let cast = re(&format!(r"{CAST}$"));
        let member = re(r"(?:\.|->)\s*$");
        let after_member = re(r"\s*(?:\.|->|\[)");
        for (ms, me) in names(after, t) {
            let prefix = &after[..ms];
            let at = he + ms;
            let c = cast.search(prefix, 0);
            if c.is_some() && after_member.match_at(&after[me..], 0).is_none() {
                casts.push((he + c.unwrap()[0].unwrap(), he + me));
            } else if write.match_at(&after[me..], 0).is_some() && member.search(prefix, 0).is_none() {
                writes.push(enclosing(clean, at, part.opening, part.end));
            } else if !writes.iter().any(|&(a, b)| a <= at && at < b) {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }
        let op = operand(expr);
        let mut body = cs(fresh);
        for p in [&cs(" = ")[..], &op, &cs(" < 0 ? 0 : "), &op, &cs(" >= 256 ? 255 : "), &op, &cs(";\n"), &indent(&part.source, hs), dst, &cs(" = "), &cs(fresh), &cs(";")] {
            body.extend_from_slice(p);
        }
        let mut edits: Vec<Edit> = vec![(hs, he, body)];
        edits.extend(casts.iter().map(|&(a, b)| (a, b, cs(fresh))));
        let end = start + decl.1;
        let mut ins = cs("\n");
        ins.extend(indent(&part.source, start + decl.0));
        ins.extend(cs(&format!("u8 {fresh};")));
        edits.push((end, end, ins));
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result.truncate(LIMIT);
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    children(source, name)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_narrow_store.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
