//! global_pointer_site_local.py: a global pointer read at several separate statements, read at each into one shared
//! local (optionally with the first statements of one site in a one-shot scope).
use super::csource::{splitlines_keep, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const MAX_SITES: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn pointer_globals(source: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let ext = re(&format!(
        r"\bextern\s+((?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT}\s*\*+)\s*({IDENT})\s*;"
    ));
    let mut found: Vec<(Text, Text)> = vec![];
    for text in [header, source] {
        for hit in finditer(&ext, text, 0, text.len()) {
            let typ = strip(group(text, &hit, 1));
            let mut k = typ.len();
            while k > 0 && typ[k - 1] == '*' {
                k -= 1;
            }
            let mut head = rstrip(&typ[..k]).to_vec();
            head.push(' ');
            head.extend(&typ[k..]);
            let name = group(text, &hit, 2).to_vec();
            match found.iter().position(|(n, _)| *n == name) {
                Some(p) => found[p].1 = head,
                None => found.push((name, head)),
            }
        }
    }
    found
}

/// (start, end, indent, clean text) of every line of the function's body.
type Line = (usize, usize, Text, Text);

fn lines_of(source: &[char], part: &View) -> Vec<Line> {
    let mut out = vec![];
    let mut at = part.opening + 1;
    for line in splitlines_keep(slice(source, part.opening + 1, part.end)) {
        let start = at;
        at += line.len();
        let mut trimmed = line.len();
        while trimmed > 0 && (line[trimmed - 1] == '\r' || line[trimmed - 1] == '\n') {
            trimmed -= 1;
        }
        let end = start + trimmed;
        let lead = line.len() - lstrip(line).len();
        out.push((start, end, line[..lead].to_vec(), slice(&part.clean, start, end).to_vec()));
    }
    out
}

fn plain(clean_line: &[char], before: &[char]) -> bool {
    let text = strip(clean_line);
    let keyword = re(r"^\s*(?:if|for|while|do|switch|return|break|continue|goto|case|default|else)\b");
    let declaration = re(&format!(r"^\s*(?:(?:static|register|const|volatile|unsigned|signed|struct)\s+)*{IDENT}[\s*]+{IDENT}\s*(?:=|;|\[|,)"));
    text.last() == Some(&';')
        && matches!(before.last(), Some(';' | '{' | '}'))
        && keyword.match_at(text, 0).is_none()
        && declaration.match_at(text, 0).is_none()
        && !text.iter().any(|&c| c == '{' || c == '}')
        && re(r"\b(?:break|continue|return|goto)\b").search(text, 0).is_none()
}

fn reads(clean_line: &[char], symbol: &[char]) -> Vec<(usize, usize)> {
    let hits = re(&format!(r"(?<![\w.&]){}\b", st(&escape(symbol)))).find_all(clean_line);
    let assign = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)");
    if hits.is_empty() || hits.iter().any(|h| assign.match_at(&clean_line[h[1].unwrap()..], 0).is_some()) {
        return vec![];
    }
    hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap())).collect()
}

fn local_name(clean: &[char], symbol: &[char]) -> Text {
    let mut base = cs("p");
    let skip = if symbol.len() >= 2 && symbol[0].is_ascii_alphabetic() && symbol[1] == '_' { 2 } else { 0 };
    base.extend(&symbol[skip..]);
    let mut name = base.clone();
    let mut n = 2;
    while re(&format!(r"\b{}\b", st(&escape(&name)))).search(clean, 0).is_some() {
        name = cs(&format!("{}_{n}", st(&base)));
        n += 1;
    }
    name
}

fn site_text(source: &[char], line: &Line, spans: &[(usize, usize)], symbol: &[char], local: &[char]) -> Vec<Text> {
    let (start, end) = (line.0, line.1);
    let raw = slice(source, start, end);
    let text = strip(raw);
    let offset = start + (raw.len() - lstrip(raw).len());
    let mut pos = 0usize;
    let mut pieces: Text = vec![];
    for &(a, b) in spans {
        // spans are relative to the line start
        pieces.extend(slice(text, pos, (a + start).saturating_sub(offset)));
        pieces.extend(local);
        pos = (b + start).saturating_sub(offset);
    }
    pieces.extend(slice(text, pos, text.len()));
    let mut assign = local.to_vec();
    assign.extend(cs(" = "));
    assign.extend(symbol);
    assign.push(';');
    vec![assign, pieces]
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let lines = lines_of(source, &part);
    let mut out: Vec<(Text, Text)> = vec![];
    for (symbol, ctype) in pointer_globals(source, header) {
        let mut sites: Vec<(usize, Vec<(usize, usize)>)> = vec![];
        for (i, line) in lines.iter().enumerate() {
            let before = rstrip(slice(clean, 0, line.0));
            let spans = reads(&line.3, &symbol);
            if !spans.is_empty() && plain(&line.3, before) {
                sites.push((i, spans.iter().map(|&(a, b)| (line.0 + a, line.0 + b)).collect()));
            }
        }
        if sites.len() < 2 {
            continue;
        }
        sites.truncate(MAX_SITES);
        let site_rows: Vec<usize> = sites.iter().map(|s| s.0).collect();
        let local = local_name(clean, &symbol);
        let indent: Text = lines.iter().find(|l| !strip(&l.3).is_empty()).map_or(cs("    "), |l| l.2.clone());
        let mut dtext = cs("\n");
        dtext.extend(&indent);
        dtext.extend(&ctype);
        if ctype.last() != Some(&'*') {
            dtext.push(' ');
        }
        dtext.extend(&local);
        dtext.push(';');
        let declaration: Edit = (part.opening + 1, part.opening + 1, dtext);
        let body = |i: usize, spans: &[(usize, usize)]| -> Vec<Text> {
            let rel: Vec<(usize, usize)> = spans.iter().map(|&(a, b)| (a - lines[i].0, b - lines[i].0)).collect();
            site_text(source, &lines[i], &rel, &symbol, &local)
        };
        let joined = |i: usize, spans: &[(usize, usize)]| -> Text {
            let parts: Vec<Text> = body(i, spans).into_iter().map(|t| [lines[i].2.clone(), t].concat()).collect();
            parts.join(&'\n')
        };
        let mut plain_edits: Vec<Edit> = vec![declaration.clone()];
        for (i, spans) in &sites {
            plain_edits.push((lines[*i].0, lines[*i].1, joined(*i, spans)));
        }
        out.push((cs("global_pointer_site_local"), edit(source, &plain_edits)));
        let neighbour = |i: usize, step: isize| -> Option<usize> {
            let j = i as isize + step;
            if j < 0 || j as usize >= lines.len() {
                return None;
            }
            let j = j as usize;
            if site_rows.contains(&j) || lines[j].2 != lines[i].2 {
                return None;
            }
            let before = rstrip(slice(clean, 0, lines[j].0));
            if plain(&lines[j].3, before) { Some(j) } else { None }
        };
        for (i, spans) in &sites {
            let (prev, nxt) = (neighbour(*i, -1), neighbour(*i, 1));
            let mut combos: Vec<(Option<usize>, Option<usize>)> = vec![];
            for c in [(None, None), (None, nxt), (prev, None), (prev, nxt)] {
                if !combos.contains(&c) {
                    combos.push(c);
                }
            }
            for (p, n) in combos {
                let pad = &lines[*i].2;
                let mut inner: Vec<Text> = vec![];
                if let Some(p) = p {
                    inner.push(strip(slice(source, lines[p].0, lines[p].1)).to_vec());
                }
                inner.extend(body(*i, spans));
                if let Some(n) = n {
                    inner.push(strip(slice(source, lines[n].0, lines[n].1)).to_vec());
                }
                let mut scoped = pad.clone();
                scoped.extend(cs("do {\n"));
                for t in &inner {
                    scoped.extend(pad);
                    scoped.extend(cs("    "));
                    scoped.extend(t);
                    scoped.push('\n');
                }
                scoped.extend(pad);
                scoped.extend(cs("} while (0);"));
                let lo = p.map_or(lines[*i].0, |p| lines[p].0);
                let hi = n.map_or(lines[*i].1, |n| lines[n].1);
                let mut edits: Vec<Edit> = vec![declaration.clone(), (lo, hi, scoped)];
                for (k, s) in &sites {
                    if k != i {
                        edits.push((lines[*k].0, lines[*k].1, joined(*k, s)));
                    }
                }
                let child = edit(source, &edits);
                if out.iter().all(|(_, t)| *t != child) {
                    out.push((cs("global_pointer_site_local"), child));
                }
            }
        }
    }
    let _ = span;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_pointer_site_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
