//! minimum_result_copy.py: a call's result that later arms overwrite with smaller candidates, kept apart from the minimum.
//! `None` (keep the Python): never (all inputs are answered).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;

const I: &str = r"[A-Za-z_]\w*";

fn re(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn count(l: &[char], c: char) -> i64 {
    l.iter().filter(|&&x| x == c).count() as i64
}

/// `_sites(lines)`: (variable, first line, insert line, last line) for each candidate.
fn sites(lines: &[Text]) -> Vec<(Text, usize, usize, usize)> {
    let head = re(&format!(r"[ \t]*({I})\s*=\s*{I}\s*\(.*\)\s*;\s*$"), 0);
    let step = re(&format!(r"[ \t]*(?:(?:{I}\s*=\s*)?{I}\s*\(.*\)|[\w*().&>\- ]+\s*=\s*[^;]+)\s*;\s*$"), 0);
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = head.match_at(line, 0) else { continue };
        let v: Text = line[m[2].unwrap()..m[3].unwrap()].to_vec();
        let vs: String = v.iter().collect();
        let word = re(&format!(r"\b{vs}\b"), 0);
        let mut k = i + 1;
        while k < lines.len() && step.match_at(&lines[k], 0).is_some() && word.search(&lines[k], 0).is_none() {
            k += 1;
        }
        let insert = k;
        let mut last = None;
        let mut sets_inside = 0;
        let mut depth: i64 = 0;
        let assign = re(&format!(r"\s*{vs}\s*=(?!=)"), 0);
        let test = re(&format!(r"\s*if \({vs} < "), 0);
        for j in k..(k + 80).min(lines.len()) {
            depth += count(&lines[j], '{') - count(&lines[j], '}');
            if depth < 0 {
                break;
            }
            if assign.match_at(&lines[j], 0).is_some() {
                if depth == 0 {
                    break;
                }
                sets_inside += 1;
            }
            if depth == 0 && test.match_at(&lines[j], 0).is_some() {
                last = Some(j);
                break;
            }
        }
        if let Some(last) = last {
            if sets_inside > 0 {
                out.push((v, i, insert, last));
            }
        }
    }
    out
}

/// `_apply(lines, sites, names)`.
fn apply(lines: &[Text], chosen: &[&(Text, usize, usize, usize)], names: &mut BTreeSet<Text>) -> (Vec<Text>, Vec<(Text, Text)>) {
    let mut lines: Vec<Text> = lines.to_vec();
    let mut decls = vec![];
    let mut order: Vec<&(Text, usize, usize, usize)> = chosen.to_vec();
    order.sort_by(|a, b| b.1.cmp(&a.1));
    for (v, _first, insert, last) in order.into_iter().map(|s| (&s.0, s.1, s.2, s.3)) {
        let mut b = join(&[&cs("best_"), v]);
        while names.contains(&b) {
            b.push('_');
        }
        names.insert(b.clone());
        let vs: String = v.iter().collect();
        let lead = re(&format!(r"^(\s*){vs}(\s*=(?!=))"), 0);
        for j in insert..=last {
            if let Some(m) = lead.search(&lines[j], 0) {
                let l = &lines[j];
                let new = join(&[&l[m[2].unwrap()..m[3].unwrap()], &b, &l[m[4].unwrap()..m[5].unwrap()], &l[m[1].unwrap()..]]);
                lines[j] = new;
            }
        }
        let from = join(&[&cs("if ("), v, &cs(" < ")]);
        let to = join(&[&cs("if ("), &b, &cs(" < ")]);
        let l = lines[last].clone();
        if let Some(p) = (0..l.len()).find(|&p| l[p..].starts_with(&from)) {
            lines[last] = join(&[&l[..p], &to, &l[p + from.len()..]]);
        }
        let indent: Text = lines[insert].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let ins = join(&[&indent, &b, &cs(" = "), v, &cs(";")]);
        lines.insert(insert, ins);
        decls.push((v.clone(), b));
    }
    (lines, decls)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let Some(opening) = clean[span.0..span.1].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let body = &source[opening..span.1];
    let lines: Vec<Text> = body.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let found = sites(&lines);
    if found.is_empty() {
        return Some(vec![]);
    }
    let names: BTreeSet<Text> = re(I, 0).find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let build = |chosen: &[&(Text, usize, usize, usize)]| -> Option<Text> {
        let (new, decls) = apply(&lines, chosen, &mut names.clone());
        let mut text: Text = vec![];
        for (n, l) in new.iter().enumerate() {
            if n > 0 {
                text.push('\n');
            }
            text.extend_from_slice(l);
        }
        for (v, b) in &decls {
            let vs: String = v.iter().collect();
            let decl = re(&format!(r"^([ \t]*)((?:register\s+)?(?:f32|float|f64|double|s32|int))\s+{vs}\s*;"), crate::pyre::MULTILINE)
                .search(&text, 0)?;
            // Python: '\n%s%s %s;' % (indent, type, b)
            let ins = join(&[&cs("\n"), &text[decl[2].unwrap()..decl[3].unwrap()], &text[decl[4].unwrap()..decl[5].unwrap()], &cs(" "), b, &cs(";")]);
            text = join(&[&text[..decl[1].unwrap()], &ins, &text[decl[1].unwrap()..]]);
        }
        Some(join(&[&source[..opening], &text, &source[span.1..]]))
    };
    let family = cs("minimum_result_copy");
    let mut out = vec![];
    if found.len() > 1 {
        let all: Vec<&_> = found.iter().collect();
        out.push((cs("minimum_result_copy_all"), build(&all)));
    }
    for s in found.iter().take(6) {
        out.push((family.clone(), build(&[s])));
    }
    Some(out.into_iter().filter_map(|(f, t)| t.filter(|t| !t.is_empty()).map(|t| (f, t))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "minimum_result_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
