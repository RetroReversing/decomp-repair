//! fence_regroup.py: a search's loop fences and join guard regrouped. Texts are `&[char]`, offsets code points. Complete.
use super::csource::{blank as _blank, strip};
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, INTEGER};
use super::line_scan::lines;
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, join};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "fence_regroup";
const FLAGS: usize = 3;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn call_in() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|sizeof|return)\b){IDENT}\s*\("))
}

fn owns_jump(clean: &[char], brace: usize, at: usize) -> bool {
    let open = re(r"\bdo\s*\{|\b(?:for|while|switch)\s*\([^{};]*\)\s*\{");
    for hit in finditer(&open, clean, brace + 1, at) {
        let opening = hit[1].unwrap() - 1;
        if let Some(stop) = close(clean, opening, '{', '}') {
            if stop > at && opening > brace {
                return true;
            }
        }
    }
    false
}

/// `_fences(part)`: `(start, brace, end, stop)` of each `do { S } while (0);`.
pub(crate) fn fences(part: &View) -> Vec<(usize, usize, usize, usize)> {
    let clean = &part.clean;
    let fence = re(r"\bdo\s*\{");
    let fence_end = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let jump = re(r"\b(?:break|continue)\b");
    let mut found = vec![];
    for hit in finditer(&fence, clean, part.opening, part.end) {
        let brace = hit[1].unwrap() - 1;
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        let Some(tail) = fence_end.match_at(slice(clean, end, clean.len()), 0) else { continue };
        let jumps: Vec<usize> = jump.find_all(slice(clean, brace, end)).iter().map(|j| brace + j[0].unwrap()).collect();
        if jumps.iter().any(|&at| !owns_jump(clean, brace, at)) {
            continue;
        }
        found.push((hit[0].unwrap(), brace, end, end + tail[1].unwrap()));
    }
    found
}

fn fence_open(source: &[char], name: &[char]) -> Option<Text> {
    let mut text: Text = source.to_vec();
    let mut narrowed = false;
    let tail_re = re(r"(?:(?<=[;{}])|^)[ \t]*\n?((?:[ \t]*[^;{}\n]+;[ \t]*\n){2}|(?:[ \t]*[^;{}\n]+;[ \t]*\n[ \t]*[^;{}\n]+;))\s*$");
    for _ in 0..64 {
        let part = view(&text, name)?;
        let fs = fences(&part);
        if fs.is_empty() {
            break;
        }
        let (start, brace, end, stop) = fs[0];
        let body: Text = slice(&text, brace + 1, end - 1).to_vec();
        let outer = !fs[1..].iter().any(|&(a, _, _, d)| a < start && stop <= d) && !narrowed;
        let tail = tail_re.search(&body, 0);
        let tail_start = tail.as_ref().map(|t| t[2].unwrap());
        if outer && tail.is_some() && (end - 1 - body.len() + tail_start.unwrap()) > brace {
            let t = tail.unwrap();
            narrowed = true;
            let keep = rstrip(&body[..t[2].unwrap()]).to_vec();
            let last_raw = &body[t[2].unwrap()..t[3].unwrap()];
            let mut a = 0;
            let mut b = last_raw.len();
            while a < b && last_raw[a] == '\n' {
                a += 1;
            }
            while b > a && last_raw[b - 1] == '\n' {
                b -= 1;
            }
            let last = &last_raw[a..b];
            let inner: Text = last.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let line_start = text[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let lead = &text[line_start..start];
            let outer_indent: Text = if strip(lead).is_empty() { lead.to_vec() } else { vec![] };
            let mut words: Vec<Text> = vec![];
            for x in last.split(|&c| c == '\n') {
                let s = strip(x);
                if !s.is_empty() {
                    words.push(s.to_vec());
                }
            }
            let joined = words.join(&' ');
            let mut next = text[..start].to_vec();
            next.push('{');
            next.extend(keep);
            next.push('\n');
            next.extend(inner);
            next.extend(cs("do __KEEP__ { "));
            next.extend(joined);
            next.extend(cs(" } while (0);\n"));
            next.extend(outer_indent);
            next.push('}');
            next.extend_from_slice(&text[stop..]);
            text = next;
        } else {
            let mut next = text[..start].to_vec();
            next.push('{');
            next.extend(body);
            next.push('}');
            next.extend_from_slice(&text[stop..]);
            text = next;
        }
    }
    let k = cs("do __KEEP__ {");
    let mut out: Text = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(&k) {
            out.extend(cs("do {"));
            i += k.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    if out != source { Some(out) } else { None }
}

/// `_guards(part, source)`: identical-arm guards, as ARMS matches (group 2 cond, 3 and 4 the arms).
fn guards(part: &View) -> Vec<Vec<Option<usize>>> {
    let arms = re(r"(\bif\s*\(([^;{}]*)\)\s*)\{([^{}]*)\}\s*else\s*\{([^{}]*)\}");
    let norm = |t: &[char]| -> Text {
        let mut out = vec![];
        for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.extend_from_slice(w);
        }
        out
    };
    finditer(&arms, &part.clean, part.opening, part.end)
        .into_iter()
        .filter(|m| {
            let a = norm(&part.clean[m[6].unwrap()..m[7].unwrap()]);
            let b = norm(&part.clean[m[8].unwrap()..m[9].unwrap()]);
            a == b && !a.is_empty()
        })
        .collect()
}

fn tail_guard_collapse(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (call, eff, cast) = (call_in(), re(r"(?<![=!<>])=(?!=)|\+\+|--"), re(r"\(\s*[su](?:8|16|32)\s*\)"));
    let mut edits: Vec<Edit> = vec![];
    for m in guards(&part) {
        let a = &part.clean[m[6].unwrap()..m[7].unwrap()];
        let cond = &part.clean[m[4].unwrap()..m[5].unwrap()];
        let cond_nocast = super::csource::sub(&cast, cond, &[]);
        if call.search(a, 0).is_some() || eff.search(&cond_nocast, 0).is_some() || call.search(cond, 0).is_some() {
            continue;
        }
        let body = strip(&source[m[6].unwrap()..m[7].unwrap()]);
        let m0 = m[0].unwrap();
        let ls = part.clean[..m0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = part.clean[ls..m0].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut statements: Vec<Text> = vec![];
        for l in body.split(|&c| c == '\n') {
            let s = strip(l);
            if !s.is_empty() {
                statements.push(s.to_vec());
            }
        }
        let sep = join(&[&cs("\n"), &indent]);
        edits.push((m0, m[1].unwrap(), statements.join(&sep[..])));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

fn join_guard_flag(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = slice(&part.clean, 0, part.opening);
    let ext = re_m(&format!(r"^[ \t]*extern\s+(?:{INTEGER})\s+({IDENT})\s*;[ \t]*$"));
    let scalars: Vec<Text> = ext.find_all(head).iter().map(|m| head[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let call = call_in();
    let ident_full = format!(r"(?:{IDENT})\Z");
    let mut out = vec![];
    for m in guards(&part) {
        let cond = strip(&part.clean[m[4].unwrap()..m[5].unwrap()]);
        let a = &part.clean[m[6].unwrap()..m[7].unwrap()];
        if re(&ident_full).match_at(cond, 0).is_none() || call.search(a, 0).is_none() {
            continue;
        }
        let before = slice(&part.clean, part.opening, m[0].unwrap());
        let c = esc(cond);
        let p = head.iter().rposition(|&x| x == '(').map_or(head.len().saturating_sub(1), |p| p);
        if re(&format!(r"(?<![\w.>]){c}\s*(?:[-+*&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{c}\b|{c}\s*(?:\+\+|--)")).search(before, 0).is_some()
            || re(&format!(r"\b{c}\b")).search(&head[p..], 0).is_some()
        {
            continue;
        }
        let mut flags: Vec<Text> = vec![];
        for g in re(&format!(r"\bif\s*\(\s*({IDENT})\s*(?:!=\s*0\s*)?\)")).find_all(before) {
            let gname = before[g[2].unwrap()..g[3].unwrap()].to_vec();
            if scalars.contains(&gname) && !flags.contains(&gname) {
                flags.push(gname);
            }
        }
        for flag in flags.into_iter().take(FLAGS) {
            out.push(edit(source, &[(m[4].unwrap(), m[5].unwrap(), flag)]));
        }
    }
    out
}

fn init_after_call(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() {
        return None;
    }
    let body = lines(&part, source);
    let region = slice(&part.clean, part.opening, part.end);
    let mut local: Vec<Text> = vec![];
    for m in re(&format!(r"(?<![\w*])(?:{INTEGER})\s+({IDENT})\s*[;=,]")).find_all(region) {
        let n = region[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !address_taken(part.body(), &n) && !local.contains(&n) {
            local.push(n);
        }
    }
    let const_init = re(&format!(r"^([ \t]*)({IDENT})\s*=\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*;\s*$"));
    let call_line = re(&format!(r"^[ \t]*(?!(?:if|while|for|switch|return)\b){IDENT}\s*\([^;{{}}]*\)\s*;\s*$"));
    let mut edits: Vec<Edit> = vec![];
    for i in 0..body.len().saturating_sub(1) {
        let Some(init) = const_init.match_at(&body[i].text, 0) else { continue };
        let nm = grp(&body[i].text, &init, 2).unwrap();
        if !local.iter().any(|l| l == nm)
            || call_line.match_at(&body[i + 1].text, 0).is_none()
            || re(&format!(r"(?<![\w.>]){}\b", esc(nm))).search(&body[i + 1].text, 0).is_some()
        {
            continue;
        }
        edits.push((body[i].start, body[i + 1].end, join(&[&body[i + 1].source, &cs("\n"), &body[i].source, &cs("\n")])));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let _ = (_blank as fn(&[char]) -> Vec<char>, fullmatch as fn(&[&[char]], u32, &[char]) -> Option<Vec<Option<usize>>>);
    let opened = fence_open(source, name);
    let collapsed = tail_guard_collapse(source, name);
    let after = init_after_call(source, name);
    let flags = join_guard_flag(source, name);
    let mut single: Vec<(String, Text)> = vec![];
    if let Some(t) = &opened {
        single.push(("fence_open".into(), t.clone()));
    }
    if let Some(t) = &collapsed {
        single.push(("tail_guard_collapse".into(), t.clone()));
    }
    if let Some(t) = &after {
        single.push(("init_after_call".into(), t.clone()));
    }
    for t in &flags {
        single.push(("join_guard_flag".into(), t.clone()));
    }
    let mut combined: Vec<(String, Text)> = vec![];
    for flag_index in 0..1usize.max(flags.len().min(FLAGS)) {
        let mut text: Text = source.to_vec();
        let mut used = 0;
        let steps: [fn(&[char], &[char]) -> Option<Text>; 3] = [fence_open, tail_guard_collapse, init_after_call];
        for step in steps {
            if let Some(changed) = step(&text, name) {
                text = changed;
                used += 1;
            }
        }
        if !flags.is_empty() {
            let changed = join_guard_flag(&text, name);
            if changed.len() > flag_index {
                text = changed[flag_index].clone();
                used += 1;
            }
        }
        if used >= 2 && text != source && !combined.iter().any(|(_, t)| *t == text) {
            combined.push((FAMILY.into(), text));
        }
    }
    let mut result = combined;
    result.extend(single.into_iter().filter(|(_, t)| t != source));
    let mut out: Vec<(String, Text)> = vec![];
    for (family, text) in result {
        if !out.iter().any(|(_, t)| *t == text) {
            out.push((family, text));
        }
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_regroup.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
