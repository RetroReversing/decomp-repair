//! terminal_guard_repairs.py: equivalent terminal branch layouts, including candidate-owned inline helpers.
//! Complete for every argument.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, strip, sub};
use super::{cs, escape};

const FAMILY: &str = "terminal_guard_layout";
const LIMIT: usize = 6;

fn parts(source: &[char], name: &[char]) -> Vec<(Vec<char>, View)> {
    let mut names: Vec<Vec<char>> = vec![name.to_vec()];
    let Some(target) = view(source, name) else { return vec![] };
    let helper = re(&format!(r"\bstatic\s+(?:inline|__inline__|__inline)\s+void\s+({IDENT})\s*\("));
    let blanked = blank(source);
    for hit in helper.find_all(&blanked) {
        let h = grp(&blanked, &hit, 1).unwrap();
        let e: String = escape(h).iter().collect();
        if h != name && re(&format!(r"\b{e}\s*\(")).search(target.body(), 0).is_some() {
            names.push(h.to_vec());
        }
        if names.len() == 3 {
            break;
        }
    }
    let mut seen: Vec<Vec<char>> = vec![];
    let mut out = vec![];
    for n in names {
        if seen.contains(&n) {
            continue;
        }
        seen.push(n.clone());
        if let Some(p) = view(source, &n) {
            out.push((n, p));
        }
    }
    out
}

fn allowed(part: &View, source: &[char], header: &[char], name: &[char]) -> bool {
    let mut raw = source.to_vec();
    raw.push('\n');
    raw.extend_from_slice(header);
    let has = |needle: &str| super::pattern_repairs::contains(&raw, needle);
    if re(r"\\(?:\r\n?|\n)").search(&raw, 0).is_some() || has("??") || has("%:") {
        return false;
    }
    let context = blank(&raw);
    if re(r"\b(?:operator|class|template|namespace)\b").search(&context, 0).is_some() {
        return false;
    }
    for d in re_m(r"^\s*#\s*(\w+)").find_all(&context) {
        if grp(&context, &d, 1).unwrap() != cs("define").as_slice() {
            return false;
        }
    }
    let body = part.body();
    if re(r"\b(?:goto|case|default|for|while|do|break|continue|asm|__asm|__asm__|setjmp|longjmp|_Pragma|__LINE__|__COUNTER__|__FILE__|__label__|class|template|namespace|try|catch|throw|co_await|co_return|co_yield)\b")
        .search(body, 0)
        .is_some()
    {
        return false;
    }
    if re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)")).search(body, 0).is_some() {
        return false;
    }
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b([^\n]*)"));
    for hit in define.find_all(&context) {
        let m = grp(&context, &hit, 1).unwrap();
        let ms: String = m.iter().collect();
        let nm: String = name.iter().collect();
        if ms == nm || ["void", "return", "static", "inline", "__inline__", "__inline"].contains(&ms.as_str()) {
            return false;
        }
        let e: String = escape(m).iter().collect();
        if re(&format!(r"\b{e}\b")).search(body, 0).is_none() {
            continue;
        }
        let null: String = sub(&re(r"\s+"), &[], grp(&context, &hit, 2).unwrap(), 0).iter().collect();
        if ms != "NULL" || !["0", "0L", "(0)", "((void*)0)", "(void*)0", "__null"].contains(&null.as_str()) {
            return false;
        }
    }
    true
}

pub fn declarations(part: &View, start: usize, end: usize) -> bool {
    if locals_for(part).iter().any(|d| start <= d.start && d.start < end) {
        return true;
    }
    let text = slice(&part.clean, start, end);
    if re(r"\b(?:_Alignas|alignas|__attribute__|__declspec|typeof|__typeof__|decltype|auto|struct|union|enum|typedef)\b")
        .search(text, 0)
        .is_some()
    {
        return true;
    }
    re(&format!(
        r"(?:^|[;{{}}])\s*(?!return\b|if\b|else\b)(?:{IDENT}\s+)+(?:[&*]\s*)*{IDENT}\s*(?:[=;,\[])"
    ))
    .search(text, 0)
    .is_some()
}

fn dedupe(result: Vec<(String, Vec<char>)>) -> Vec<(String, Vec<char>)> {
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for r in result {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Vec<char>)> {
    if source.len().max(header.len()) > 128000 {
        return vec![];
    }
    let mut result: Vec<(String, Vec<char>)> = vec![];
    let if_re = re(r"\bif\s*\(");
    for (selected, mut part) in parts(source, name) {
        // find() can include whitespace after the definition; use the actual brace.
        match close(&part.clean, part.opening, '{', '}') {
            Some(e) if e != 0 => part.end = e,
            _ => continue,
        }
        if !allowed(&part, source, header, &selected) {
            continue;
        }
        let body = part.body().to_vec();
        for hit in finditer(&if_re, &body, 0, body.len()) {
            let start = part.opening + 1 + hit[0].unwrap();
            let prefix = slice(&part.clean, part.opening + 1, start);
            if re(r"\b(?:if|else|return)\b|[{}]").search(prefix, 0).is_some() {
                continue;
            }
            let a = part.opening + 1 + hit[1].unwrap() - 1;
            let condition_end = close_paren(&part.clean, a);
            let left = match condition_end {
                Some(ce) if ce != 0 => re(r"\s*\{").match_at(slice(&part.clean, ce, part.clean.len()), 0),
                _ => None,
            };
            let (Some(left), Some(ce)) = (left, condition_end) else { continue };
            let opening = ce + left[1].unwrap() - 1;
            let end = match close(&part.clean, opening, '{', '}') {
                Some(e) if e != 0 => e,
                _ => continue,
            };
            let condition = slice(source, a + 1, ce - 1);
            let arm = slice(source, opening + 1, end - 1);
            let other = re(r"\s*else\s*\{").match_at(slice(&part.clean, end, part.clean.len()), 0);
            if let Some(other) = other {
                let right = end + other[1].unwrap() - 1;
                let Some(right_end) = close(&part.clean, right, '{', '}').filter(|&e| e != 0) else { continue };
                if !strip(slice(&part.clean, right_end, part.end - 1)).is_empty()
                    || declarations(&part, opening + 1, right_end - 1)
                    || re(r"\breturn\b").search(slice(&part.clean, opening + 1, right_end - 1), 0).is_some()
                {
                    continue;
                }
                // Only a void definition can replace implicit function exit with return;.
                let e: String = escape(&selected).iter().collect();
                if re(&format!(r"\bvoid\s+{e}\s*\([^;{{}}]*\)\s*$"))
                    .search(slice(&part.clean, 0, part.opening), 0)
                    .is_none()
                {
                    continue;
                }
                let second = slice(source, right + 1, right_end - 1);
                let mut one = cs("if (");
                one.extend_from_slice(condition);
                one.extend(cs(") {"));
                one.extend_from_slice(arm);
                one.extend(cs("return;}"));
                one.extend_from_slice(second);
                let mut two = cs("if (!(");
                two.extend_from_slice(condition);
                two.extend(cs(")) {"));
                two.extend_from_slice(second);
                two.extend(cs("return;}"));
                two.extend_from_slice(arm);
                for t in [one, two] {
                    let ed: Edit = (start, right_end, t);
                    result.push((FAMILY.to_string(), edit(source, &[ed])));
                }
            } else {
                let tail_clean = slice(&part.clean, end, part.end - 1);
                let returned = fullmatch(&[&cs(r"\s*return\s+[^;{}]+;\s*")], 0, slice(&part.clean, opening + 1, end - 1));
                if returned.is_none()
                    || re(r"\breturn\s+[^;{}]+;\s*$").search(tail_clean, 0).is_none()
                    || re(r"\b(?:if|else)\b|[{}]").search(tail_clean, 0).is_some()
                    || declarations(&part, end, part.end - 1)
                {
                    continue;
                }
                let tail = slice(source, end, part.end - 1);
                let mut t = cs("if (!(");
                t.extend_from_slice(condition);
                t.extend(cs(")) {"));
                t.extend_from_slice(tail);
                t.extend(cs("} else {"));
                t.extend_from_slice(arm);
                t.push('}');
                let ed: Edit = (start, part.end - 1, t);
                result.push((FAMILY.to_string(), edit(source, &[ed])));
            }
            if result.len() >= LIMIT {
                return dedupe(result);
            }
        }
    }
    dedupe(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "terminal_guard_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
