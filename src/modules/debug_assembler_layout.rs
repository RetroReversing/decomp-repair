//! debug_assembler_layout.py: line layouts for legacy MIPS debug builds, where the assembler decides a jump's delay slot
//! and a hazard nop. `variants(source, name, flags, header, arch)` (default `limit=24`) returns `[(family, new_source)]`.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const LIMIT: usize = 24;
const TYPE: &str = r"(?:(?:unsigned|signed|const)\s+)*(?:[us](?:8|16|32|64)|f32|f64|int|long|short|char|AddrWord)";
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}

fn is_debug(flags: &[Text]) -> bool {
    let r = re(r"(?:-g(?:[0-3]|gdb[0-3]?)?)\Z");
    let debug: Vec<&Text> = flags.iter().filter(|f| r.match_at(f, 0).is_some()).collect();
    match debug.last() {
        Some(l) => st(l) != "-g0" && st(l) != "-ggdb0",
        None => false,
    }
}

fn indent_of(text: &[char], pos: usize) -> Text {
    let start = text[..pos.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    text[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn starts_statement(clean: &[char], pos: usize, opening: usize) -> bool {
    matches!(rstrip(slice(clean, opening, pos)).last(), Some(';' | '{' | '}'))
}

fn operand_lines(part: &View, source: &[char]) -> Vec<Edit> {
    let clean = &part.clean;
    let mut found = vec![];
    let names: BTreeSet<Text> = re(IDENT).find_all(clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let pattern = re(&format!(r"({TYPE})\s+({IDENT})\s*=\s*\("));
    let tail_re = re(r"\s*([*/%])\s*([^;{}]+);");
    let ops = re(r"[-+*/%<>&|^]");
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !starts_statement(clean, hs, part.opening) {
            continue;
        }
        let stop = close(clean, he - 1, '(', ')');
        let tail = stop.and_then(|s| tail_re.match_at(slice(clean, s, clean.len()), 0));
        let (Some(stop), Some(tail)) = (stop, tail) else { continue };
        let inner = slice(clean, he, stop - 1);
        let tail_end = tail[1].unwrap();
        if ops.search(inner, 0).is_none() || slice(clean, hs, stop + tail_end).contains(&'\n') {
            continue;
        }
        let name = st(group(clean, &hit, 2));
        let temp = format!("{name}_operand");
        if names.contains(&cs(&temp)) {
            continue;
        }
        let indent = st(&indent_of(clean, hs));
        let kind = st(group(clean, &hit, 1));
        let first = st(strip(slice(source, he, stop - 1)));
        let (rs, re_) = (tail[4].unwrap(), tail[5].unwrap());
        let rest = st(strip(slice(source, stop + rs, stop + re_)));
        let op = st(group(slice(clean, stop, clean.len()), &tail, 1));
        let text = format!("{kind} {temp} = {first};\n{indent}{kind} {name} = {temp} {op} {rest};");
        found.push((hs, stop + tail_end, cs(&text)));
    }
    found
}

fn writes(text: &[char], ident: &[char]) -> bool {
    let e = st(&escape(ident));
    re(&format!(
        r"(?<![=!<>])\b{e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{e}\b|--\s*{e}\b|\b{e}\s*(?:\+\+|--)|(?&)\s*{e}\b"
    ))
    .search(text, 0)
    .is_some()
}

type Site = (Edit, Option<Vec<Edit>>);

fn if_sites(part: &View, source: &[char]) -> Vec<Site> {
    let clean = &part.clean;
    let mut sites = vec![];
    let head = &clean[..part.end.min(clean.len())];
    for hit in re(r"\bif\s*\(").find_all(head) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if hs <= part.opening || !starts_statement(clean, hs, part.opening) {
            continue;
        }
        if re(r"\belse\s*$").search(&clean[..hs], 0).is_some() {
            continue;
        }
        let Some(cond_end) = close(clean, he - 1, '(', ')') else { continue };
        let Some(then) = re(r"\s*\{").match_at(slice(clean, cond_end, clean.len()), 0) else { continue };
        let then_open = cond_end + then[1].unwrap() - 1;
        let Some(then_end) = close(clean, then_open, '{', '}') else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(slice(clean, then_end, clean.len()), 0) else { continue };
        let else_open = then_end + other[1].unwrap() - 1;
        let else_end = close(clean, else_open, '{', '}');
        let body = slice(clean, then_open + 1, then_end - 1);
        let statement = fullmatch(r"\s*([^;{}]+;)(\s*)", body);
        let (Some(else_end), Some(statement)) = (else_end, statement) else { continue };
        if !group(body, &statement, 2).contains(&'\n') {
            continue;
        }
        let join: Edit = (then_open + 1 + statement[3].unwrap(), then_end - 1, cs(" "));
        let mut sink = None;
        let prior = rstrip(&clean[..hs]);
        let boundary: isize = if prior.last() == Some(&';') {
            [';', '{', '}'].iter().map(|&c| prior[..prior.len() - 1].iter().rposition(|&x| x == c).map_or(-1, |p| p as isize)).max().unwrap()
        } else {
            -1
        };
        let before = if boundary > part.opening as isize {
            fullmatch(&format!(r"(\s*)(({IDENT})\s*=(?!=)\s*([^;{{}}]+);)"), slice(clean, boundary as usize + 1, prior.len()))
        } else {
            None
        };
        if let Some(before) = before {
            let seg = slice(clean, boundary as usize + 1, prior.len());
            let start = boundary as usize + 1 + before[4].unwrap();
            let name = group(seg, &before, 3).to_vec();
            let value = group(seg, &before, 4).to_vec();
            let stmt_len = group(seg, &before, 2).len();
            let region = slice(clean, hs, else_end);
            let idents: BTreeSet<Text> = re(IDENT).find_all(&value).iter().map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec()).filter(|i| *i != name).collect();
            let calls: BTreeSet<Text> = re(&format!(r"\b({IDENT})\s*\(")).find_all(&value).iter().map(|m| group(&value, m, 1).to_vec()).collect();
            let has_call = calls.iter().any(|c| !KEYWORDS.contains(&st(c).as_str()));
            if fullmatch(r"[\w\s()+\-*/%<>&|^~!?:]*", &value).is_some()
                && !has_call
                && re(&format!(r"\b{}\b", st(&escape(&name)))).search(region, 0).is_none()
                && !idents.iter().any(|i| writes(region, i))
                && re(r"\b(?:goto|return|break|continue)\b|\w+\s*:(?!:)").search(region, 0).is_none()
            {
                let line_end = start + stmt_len;
                let gap = re(r"[ \t]*\n").match_at(slice(clean, line_end, clean.len()), 0);
                let cut_end = line_end + gap.map_or(0, |g| g[1].unwrap());
                let cut_start = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                if strip(&clean[cut_start..start]).is_empty() {
                    let stmt = &source[start..line_end];
                    let mut ins: Text = vec!['\n'];
                    ins.extend(indent_of(clean, hs));
                    ins.extend_from_slice(stmt);
                    sink = Some(vec![(cut_start, cut_end, vec![]), (else_end, else_end, ins)]);
                }
            }
        }
        sites.push((join, sink));
    }
    sites
}

/// `variants(source, name, flags=(), header='', arch='')` with the default `limit`.
pub fn variants(source: &[char], name: &[char], flags: &[Text], header: &[char], arch: &[char]) -> Vec<(String, Text)> {
    if (!arch.is_empty() && st(arch) != "mips") || !is_debug(flags) {
        return vec![];
    }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    if re_m(r"\b__LINE__\b|^\s*#\s*(?:line\b|\d)").search(&both, 0).is_some() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let splits = operand_lines(&part, source);
    let sites = if_sites(&part, source);
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut add = |family: &str, edits: Vec<Edit>| {
        let text = edit(source, &edits);
        if !seen.contains(&text) && result.len() < LIMIT {
            seen.push(text.clone());
            result.push((family.to_string(), text));
        }
    };
    for (join, sink) in &sites {
        if let Some(sink) = sink {
            for split in &splits {
                let mut e = vec![join.clone()];
                e.extend(sink.iter().cloned());
                e.push(split.clone());
                add("debug_assembler_layout", e);
            }
        }
    }
    for (join, sink) in &sites {
        if let Some(sink) = sink {
            if !splits.is_empty() {
                let mut e = vec![join.clone()];
                e.extend(sink.iter().cloned());
                e.extend(splits.iter().cloned());
                add("debug_assembler_layout", e);
            }
        }
    }
    for (join, sink) in &sites {
        let mut e = vec![join.clone()];
        e.extend(sink.iter().flatten().cloned());
        add("debug_else_jump_layout", e);
    }
    for split in &splits {
        add("debug_operand_line", vec![split.clone()]);
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "debug_assembler_layout.variants" => {
            let flags: Vec<Text> = items(a[2]).iter().map(|x| text(x)).collect();
            let v = variants(&text(a[0]), &text(a[1]), &flags, &text(a[3]), &text(a[4]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
