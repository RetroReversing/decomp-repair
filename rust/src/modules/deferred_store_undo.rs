//! deferred_store_undo.py: `t_k = E_k;` runs followed by `X_k = t_k;` written as the direct stores again.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "deferred_store_undo";
const I: &str = r"[A-Za-z_]\w*";

fn group(t: &[char], c: &[Option<usize>], n: usize) -> Text {
    t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()].to_vec()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// One run: `n` temporaries (name, expression) at `start`, then `n` stores (indent, target).
struct Run {
    start: usize,
    n: usize,
    temps: Vec<(Text, Text)>,
    stores: Vec<(Text, Text)>,
}

fn runs(lines: &[Text], clean: &[char], assign: &Regex, store: &Regex) -> Vec<Run> {
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let mut temps = vec![];
        let mut k = i;
        while k < lines.len() {
            match assign.match_at(&lines[k], 0) {
                Some(m) => {
                    temps.push((group(&lines[k], &m, 1), group(&lines[k], &m, 2)));
                    k += 1;
                }
                None => break,
            }
        }
        let n = temps.len();
        let mut ok = n >= 2 && k + n <= lines.len();
        let mut stores = vec![];
        if ok {
            for j in 0..n {
                let t = &temps[j].0;
                let m = match store.match_at(&lines[k + j], 0) {
                    Some(m) if group(&lines[k + j], &m, 3) == *t => m,
                    _ => {
                        ok = false;
                        break;
                    }
                };
                let tn: String = t.iter().collect();
                let count = rx(&[&cs(&format!(r"(?<![\w.>]){tn}\b"))], 0).find_all(clean).len();
                if count != 3 {
                    ok = false;
                    break;
                }
                stores.push((group(&lines[k + j], &m, 1), group(&lines[k + j], &m, 2)));
            }
        }
        if ok {
            out.push(Run { start: i, n, temps, stores });
            i = k + n;
        } else {
            i += 1;
        }
    }
    out
}

fn apply(lines: &[Text], sel: &[&Run]) -> Text {
    let mut lines: Vec<Text> = lines.to_vec();
    let mut names: Vec<Text> = vec![];
    let mut sorted: Vec<&&Run> = sel.iter().collect();
    sorted.sort_by(|a, b| b.start.cmp(&a.start));
    for r in sorted {
        let mut new: Vec<Text> = vec![];
        for j in 0..r.n {
            let mut l = r.stores[j].0.clone();
            l.extend_from_slice(strip(&r.stores[j].1));
            l.extend(cs(" = "));
            l.extend_from_slice(strip(&r.temps[j].1));
            l.push(';');
            new.push(l);
        }
        let end = (r.start + 2 * r.n).min(lines.len());
        lines.splice(r.start..end, new);
        names.extend(r.temps.iter().map(|t| t.0.clone()));
    }
    let mut text: Text = lines.join(&'\n');
    for t in names {
        let re = rx(&[&cs(r"^[ \t]*(?:register\s+)?[\w ]+?\s\**"), &escape(&t), &cs(r"\s*;\n")], MULTILINE);
        if let Some(m) = re.search(&text, 0) {
            let mut n = text[..m[0].unwrap()].to_vec();
            n.extend_from_slice(&text[m[1].unwrap()..]);
            text = n;
        }
    }
    text
}

/// `variants(source, name)`: [(family, child)].
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let opening = match (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') {
        Some(o) => o,
        None => return vec![],
    };
    let assign = rx(&[&cs(&format!(r"[ \t]*({I}) = ([^;]+);\s*$"))], 0);
    let store = rx(&[&cs(&format!(r"([ \t]*)([^=;]+?) = ({I});\s*$"))], 0);
    let lines: Vec<Text> = source[opening..span.1].split(|&c| c == '\n').map(|x| x.to_vec()).collect();
    let rs = runs(&lines, &clean[opening..span.1], &assign, &store);
    if rs.is_empty() {
        return vec![];
    }
    let wrap = |t: Text| -> Text {
        let mut o = source[..opening].to_vec();
        o.extend(t);
        o.extend_from_slice(&source[span.1..]);
        o
    };
    let all: Vec<&Run> = rs.iter().collect();
    let mut out = vec![];
    if rs.len() > 1 {
        out.push((cs(FAMILY), wrap(apply(&lines, &all))));
    }
    for r in rs.iter().take(6) {
        out.push((cs(FAMILY), wrap(apply(&lines, &[r]))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deferred_store_undo.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
