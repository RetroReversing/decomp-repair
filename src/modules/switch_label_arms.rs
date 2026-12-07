//! switch_label_arms.py: a `switch` whose arms `goto` labels inside the switch, written as arms that each carry their own copy of
//! the run (`variants`). Complete for every argument; a flow the Python would raise `IndexError` on (a statement that runs off the
//! end of the text) is handed back (`ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, view, View};
use super::parameter_test_scope;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

const IDENT: &str = r"[A-Za-z_]\w*";
const LITERAL: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const FAMILY: &str = "switch_label_arms";
const MIXED: &str = "switch_label_arms_mixed";
const SCOPED: &str = "switch_label_arms_scoped";
const SCOPE_LIMIT: usize = 3;

type R<T> = Result<T, Bail>;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Case,
    Label,
    Stmt,
}
type Item = (Kind, usize, usize);
/// One arm: `(is_case, text)`.
type Body = Vec<(bool, Text)>;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn skip(clean: &[char], mut at: usize) -> usize {
    while at < clean.len() && py_isspace(clean[at]) {
        at += 1;
    }
    at
}

fn statement_end(clean: &[char], at: usize, limit: usize) -> R<usize> {
    if let Some(head) = re(r"(if|while|for|switch)\s*\(").match_at(clean, at) {
        let Some(stop) = close(clean, head[1].unwrap() - 1, '(', ')') else { return Ok(limit) };
        let mut stop = statement_end(clean, skip(clean, stop), limit)?;
        if group(clean, &head, 1) == ['i', 'f'] {
            let else_re = re(r"\s*else\b");
            while let Some(other) = else_re.match_at(clean, stop) {
                stop = statement_end(clean, skip(clean, other[1].unwrap()), limit)?;
            }
        }
        return Ok(stop);
    }
    if re(r"do\b").match_at(clean, at).is_some() {
        let stop = statement_end(clean, skip(clean, at + 2), limit)?;
        let Some(tail) = re(r"\s*while\s*\(").match_at(clean, stop) else { return Ok(stop) };
        let stop = close(clean, tail[1].unwrap() - 1, '(', ')');
        let semicolon = match stop {
            Some(s) if s <= limit => clean[s..limit].iter().position(|&c| c == ';').map(|p| p + s),
            _ => None,
        };
        return Ok(semicolon.map_or(limit, |p| p + 1));
    }
    if at >= clean.len() {
        return Err(Bail);
    }
    if clean[at] == '{' {
        return Ok(close(clean, at, '{', '}').unwrap_or(limit));
    }
    let mut depth = 0i64;
    for index in at..limit {
        let c = clean[index];
        depth += "({[".contains(c) as i64;
        depth -= ")}]".contains(c) as i64;
        if c == ';' && depth <= 0 {
            return Ok(index + 1);
        }
    }
    Ok(limit)
}

fn items(clean: &[char], start: usize, end: usize) -> R<Option<Vec<Item>>> {
    let case_re = re(r"(?:case\b[^:;{}?]*:|default\s*:)");
    let label_re = re(&format!(r"(?!(?:case|default|else|do)\b)({IDENT})\s*:(?!:)"));
    let mut out = vec![];
    let mut at = skip(clean, start);
    while at < end {
        if let Some(f) = case_re.match_at(clean, at) {
            out.push((Kind::Case, at, f[1].unwrap()));
            at = skip(clean, f[1].unwrap());
            continue;
        }
        if let Some(f) = label_re.match_at(clean, at) {
            out.push((Kind::Label, at, f[1].unwrap()));
            at = skip(clean, f[1].unwrap());
            continue;
        }
        let stop = statement_end(clean, at, end)?;
        if stop <= at {
            return Ok(None);
        }
        out.push((Kind::Stmt, at, stop));
        at = skip(clean, stop);
    }
    Ok(Some(out))
}

fn terminates(clean: &[char], start: usize, end: usize) -> R<bool> {
    let text = strip(&clean[start..end]);
    if fullmatch(&[&cs(r"(?:break|continue)\s*;|return\b[^;]*;|goto\s+\w+\s*;")], 0, text).is_some() {
        return Ok(true);
    }
    let Some(wrapped) = fullmatch(&[&cs(r"(?:do\s*)?(\{.*\})\s*(?:while\s*\(\s*0\s*\)\s*;)?")], DOTALL, text) else { return Ok(false) };
    let inner_text = group(text, &wrapped, 1);
    let region = &clean[start..end];
    let base = start + region.windows(inner_text.len()).position(|w| w == inner_text).unwrap_or(0);
    let inner: Vec<Item> = items(clean, base + 1, base + inner_text.len() - 1)?.unwrap_or_default().into_iter().filter(|i| i.0 == Kind::Stmt).collect();
    match inner.last() {
        Some(l) => terminates(clean, l.1, l.2),
        None => Ok(false),
    }
}

fn unwrap_goto(text: &[char]) -> Option<(Text, Text)> {
    if let Some(m) = fullmatch(&[&cs(&format!(r"\s*goto\s+({IDENT})\s*;\s*"))], 0, text) {
        return Some((vec![], group(text, &m, 1).to_vec()));
    }
    let wrapped = fullmatch(&[&cs(r"\s*do\s*\{(.*)\}\s*while\s*\(\s*0\s*\)\s*;\s*")], DOTALL, text)?;
    let body = group(text, &wrapped, 1);
    let tail = re(&format!(r"\bgoto\s+({IDENT})\s*;\s*$")).search(body, 0)?;
    let count = body.windows(4).filter(|w| *w == ['g', 'o', 't', 'o']).count();
    // `str.count` is non-overlapping; "goto" cannot overlap itself
    if count == 1 && re(r"\b(?:break|continue)\b").search(body, 0).is_none() {
        return Some((strip(&body[..tail[0].unwrap()]).to_vec(), group(body, &tail, 1).to_vec()));
    }
    None
}

fn words(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
}

/// A local's declaration: an integer type, or (#: a display-list builder whose shared texture-load tail m2c reached by
/// `goto`) a pointer, so the cursor temporaries the copied tail reuses in every arm are declared per arm too. Shared
/// across arms they were one global pseudo each and took the other register of the cursor pair (4880 -> 0 with
/// the per-arm copies; 3515 when the copies kept the function-wide names).
fn declaration_re() -> Regex {
    re_m(&format!(
        r"^[ \t]*(?:register[ \t]+)?((?:(?:unsigned|signed)[ \t]+(?:char|short|int|long)|long|int|short|char|[su](?:8|16|32))(?=[ \t])|{IDENT}[ \t]*\*+)[ \t]*({IDENT})[ \t]*;[ \t]*$"
    ))
}

fn declared(part: &View) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&declaration_re(), &part.clean, part.opening + 1, part.end) {
        let before = strip(&part.clean[part.opening + 1..hit[0].unwrap()]);
        if let Some(&l) = before.last() {
            if !";{}".contains(l) {
                continue;
            }
        }
        let n = group(&part.clean, &hit, 2).to_vec();
        let t = collapse(group(&part.clean, &hit, 1));
        match out.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 = t,
            None => out.push((n, t)),
        }
    }
    out
}

fn statements(text: &[char]) -> R<Vec<Text>> {
    let b = blank(text);
    Ok(items(&b, 0, b.len())?.unwrap_or_default().into_iter().filter(|i| i.0 == Kind::Stmt).map(|i| strip(&text[i.1..i.2]).to_vec()).collect())
}

fn split(clean: &[char], opening: usize, closing: usize) -> R<Option<Vec<Vec<Item>>>> {
    let its = items(clean, opening + 1, closing)?;
    let Some(its) = its else { return Ok(None) };
    if its.is_empty() {
        return Ok(None);
    }
    let (mut groups, mut current): (Vec<Vec<Item>>, Vec<Item>) = (vec![], vec![]);
    for item in its {
        current.push(item);
        if item.0 == Kind::Stmt && terminates(clean, item.1, item.2)? {
            groups.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    Ok(Some(groups))
}

type Labels = Vec<(Text, (usize, usize))>;

fn run(source: &[char], clean: &[char], groups: &[Vec<Item>], labels: &Labels, label: &[char], depth: usize) -> R<Option<Vec<Text>>> {
    let Some((number, index)) = labels.iter().find(|l| l.0[..] == *label).map(|l| l.1) else { return Ok(None) };
    if depth > 3 {
        return Ok(None);
    }
    let mut out: Vec<Text> = vec![];
    for item in &groups[number][index + 1..] {
        if item.0 == Kind::Label {
            continue;
        }
        if item.0 == Kind::Case {
            return Ok(None);
        }
        let text = &source[item.1..item.2];
        if let Some(tail) = unwrap_goto(text) {
            return Ok(match run(source, clean, groups, labels, &tail.1, depth + 1)? {
                None => None,
                Some(more) => {
                    out.extend(statements(&tail.0)?);
                    out.extend(more);
                    Some(out)
                }
            });
        }
        if re(r"\bgoto\b").search(&clean[item.1..item.2], 0).is_some() {
            return Ok(None);
        }
        out.push(strip(text).to_vec());
    }
    Ok(Some(out))
}

fn arms(source: &[char], clean: &[char], groups: &[Vec<Item>]) -> R<Option<Vec<Body>>> {
    let mut labels: Labels = vec![];
    for (number, g) in groups.iter().enumerate() {
        for (index, item) in g.iter().enumerate() {
            if item.0 == Kind::Label {
                let t = &clean[item.1..item.2];
                let mut e = t.len();
                while e > 0 && ": \t\n".contains(t[e - 1]) {
                    e -= 1;
                }
                let key = t[..e].to_vec();
                match labels.iter_mut().find(|l| l.0 == key) {
                    Some(l) => l.1 = (number, index),
                    None => labels.push((key, (number, index))),
                }
            }
        }
    }
    if labels.is_empty() {
        return Ok(None);
    }
    let mut result: Vec<Body> = vec![];
    let mut used = false;
    for g in groups {
        let mut body: Body = vec![];
        for item in g {
            let text = strip(&source[item.1..item.2]).to_vec();
            match item.0 {
                Kind::Case => {
                    body.push((true, text));
                    continue;
                }
                Kind::Label => continue,
                Kind::Stmt => {}
            }
            let Some((before, label)) = unwrap_goto(&source[item.1..item.2]) else {
                if re(r"\bgoto\b").search(&clean[item.1..item.2], 0).is_some() {
                    return Ok(None);
                }
                body.push((false, text));
                continue;
            };
            let Some(r) = run(source, clean, groups, &labels, &label, 0)? else { return Ok(None) };
            used = true;
            if !before.is_empty() {
                for s in statements(&before)? {
                    body.push((false, s));
                }
            }
            for s in r {
                body.push((false, s));
            }
        }
        result.push(body);
    }
    if !used {
        return Ok(None);
    }
    Ok(Some(result.into_iter().filter(|b| b.iter().any(|x| x.0)).collect()))
}

fn segments(body: &Body) -> Vec<Vec<Text>> {
    let mut out: Vec<Vec<Text>> = vec![];
    let mut current: Vec<Text> = vec![];
    for (is_case, text) in body {
        if *is_case {
            out.push(std::mem::take(&mut current));
        } else {
            current.push(text.clone());
        }
    }
    out.push(current);
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

fn scoped(arms: &[Body], declared: &[(Text, Text)], outside: &[char]) -> Vec<Text> {
    let mut found = vec![];
    for (name, _) in declared {
        let w = words(name);
        if w.search(outside, 0).is_some() {
            continue;
        }
        let users: Vec<&Body> = arms.iter().filter(|b| b.iter().any(|(c, t)| !*c && w.search(t, 0).is_some())).collect();
        if users.len() < 2 {
            continue;
        }
        let assign = re(&format!(r"{}\s*=(?!=)", esc(name)));
        let mut sound = true;
        for body in users {
            for segment in segments(body) {
                if let Some(first) = segment.iter().find(|t| w.search(t, 0).is_some()) {
                    let at = w.search(first, 0).unwrap()[0].unwrap();
                    if assign.match_at(&first[at..], 0).is_none() {
                        sound = false;
                    }
                }
            }
        }
        if sound {
            found.push(name.clone());
        }
    }
    found
}

fn assigns(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn fold(statements: &[Text], scoped: &[Text]) -> Vec<Text> {
    let mut out: Vec<Text> = statements.to_vec();
    for name in scoped {
        let w = words(name);
        let mine: Vec<usize> = (0..out.len()).filter(|&i| w.search(&out[i], 0).is_some()).collect();
        if mine.is_empty() {
            continue;
        }
        let sets: Vec<usize> = mine.iter().copied().filter(|&i| assigns(&out[i], name)).collect();
        let first = if sets.len() == 1 { fullmatch(&[&cs(&format!(r"\s*{}\s*=\s*({LITERAL})\s*;\s*", esc(name)))], 0, &out[sets[0]]).map(|m| group(&out[sets[0]], &m, 1).to_vec()) } else { None };
        let Some(first) = first else { continue };
        if sets[0] != mine[0] || mine.len() < 2 {
            continue;
        }
        for &i in &mine[1..] {
            out[i] = super::csource::sub_with(&w, &out[i], |_, _| first.clone());
        }
        out[sets[0]] = vec![];
    }
    out.into_iter().filter(|t| !t.is_empty()).collect()
}

fn compound(statements: &[Text], scoped: &[Text]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut i = 0;
    let first_p = cs(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*&\s*({LITERAL})\s*;\s*"));
    while i < statements.len() {
        if let Some(first) = fullmatch(&[&first_p], 0, &statements[i]) {
            let (f1, f2, f3) = (group(&statements[i], &first, 1).to_vec(), group(&statements[i], &first, 2).to_vec(), group(&statements[i], &first, 3).to_vec());
            if i + 1 < statements.len() && scoped.contains(&f1) && scoped.contains(&f2) && f1 != f2 {
                let second_p = cs(&format!(r"\s*([^;=]+?)\s*=\s*(?:\(\s*s32\s*\)\s*)?\(?\s*{}\s*\|\s*({LITERAL})\s*\)?\s*;\s*", esc(&f1)));
                let second = fullmatch(&[&second_p], 0, &statements[i + 1]);
                let rest: Text = statements[i + 2..].join(&' ');
                if let Some(second) = second {
                    let x = group(&statements[i + 1], &second, 1).to_vec();
                    let k = group(&statements[i + 1], &second, 2).to_vec();
                    if words(&f1).search(&rest, 0).is_none() && words(&f2).search(&rest, 0).is_none() && words(&f1).search(&x, 0).is_none() && words(&f2).search(&x, 0).is_none() {
                        out.push(cat(&[&f2, &cs(" &= "), &f3, &cs(";")]));
                        out.push(cat(&[&f2, &cs(" |= "), &k, &cs(";")]));
                        out.push(cat(&[&x, &cs(" = "), &f2, &cs(";")]));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        out.push(statements[i].clone());
        i += 1;
    }
    out
}

fn nospace(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn call_re() -> Regex {
    re(&format!(r"(?<![\w.>])(?!sizeof\b){IDENT}\s*\("))
}

fn word_updates(statements: &[Text], counter: &mut usize) -> (Vec<Text>, Vec<Text>) {
    let (mut out, mut made): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    let p = cs(&format!(r"\s*([^;=]+?)\s*=\s*(?:\(\s*s32\s*\)\s*)?\(\s*\(\s*([^;=&|]+?)\s*&\s*({LITERAL})\s*\)\s*\|\s*({LITERAL})\s*\)\s*;\s*"));
    let call = call_re();
    for text in statements {
        if let Some(hit) = fullmatch(&[&p], 0, text) {
            let (x, y, m, k) = (group(text, &hit, 1), group(text, &hit, 2), group(text, &hit, 3), group(text, &hit, 4));
            if nospace(x) == nospace(y) && call.search(x, 0).is_none() {
                *counter += 1;
                let word = cs(&format!("word{}", *counter));
                made.push(word.clone());
                out.push(cat(&[&word, &cs(" = "), x, &cs(";")]));
                out.push(cat(&[&word, &cs(" &= "), m, &cs(";")]));
                out.push(cat(&[&word, &cs(" |= "), k, &cs(";")]));
                out.push(cat(&[x, &cs(" = "), &word, &cs(";")]));
                continue;
            }
        }
        out.push(text.clone());
    }
    (out, made)
}

fn mixed(statements: Vec<Text>, scoped: &[Text]) -> Vec<Text> {
    let webs: Vec<&Text> = scoped.iter().filter(|n| statements.iter().any(|t| words(n).search(t, 0).is_some())).collect();
    let keep: Vec<&Text> = webs.into_iter().filter(|n| statements.iter().any(|t| re(&format!(r"(?<![\w.>]){}\s*(?:&|\|)=", esc(n))).search(t, 0).is_some())).collect();
    if keep.len() != 1 {
        return statements;
    }
    let web = keep[0];
    let ww = words(web);
    let Some(last) = (0..statements.len()).rev().find(|&i| ww.search(&statements[i], 0).is_some()) else { return statements };
    if fullmatch(&[&cs(&format!(r"\s*[^;=]+=\s*{}\s*;\s*", esc(web)))], 0, &statements[last]).is_none() {
        return statements;
    }
    let m = re(r"\s*([^;=]+?)\s*=").match_at(&statements[last], 0).unwrap();
    let stored = nospace(group(&statements[last], &m, 1));
    let (mut movable, mut stay): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    let call = call_re();
    let jump = re(r"\b(?:break|return|goto|continue)\b");
    for text in &statements[..last] {
        if ww.search(text, 0).is_some() {
            stay.push(text.clone());
        } else if call.search(text, 0).is_some() || nospace(text).windows(stored.len()).any(|w| w == &stored[..]) || jump.search(text, 0).is_some() {
            return statements;
        } else {
            movable.push(text.clone());
        }
    }
    let mut out = stay;
    out.extend(movable);
    out.push(statements[last].clone());
    out.extend(statements[last + 1..].iter().cloned());
    out
}

fn arm_statements(body: &Body, scoped: &[Text], mixed_: bool, counter: &mut usize) -> R<(Body, Vec<Text>)> {
    let mut out: Body = vec![];
    let mut made: Vec<Text> = vec![];
    let mut segment: Vec<Text> = vec![];
    let one_p = cs(r"do\s*\{(.*)\}\s*while\s*\(\s*0\s*\)\s*;");
    let mut flush = |segment: &mut Vec<Text>, out: &mut Body, made: &mut Vec<Text>, counter: &mut usize| -> R<()> {
        if segment.is_empty() {
            return Ok(());
        }
        let mut sts: Vec<Text> = segment.clone();
        if mixed_ {
            let mut flat = vec![];
            for text in &sts {
                match fullmatch(&[&one_p], DOTALL, text) {
                    Some(m) if re(r"\b(?:break|continue|goto)\b").search(group(text, &m, 1), 0).is_none() => flat.extend(statements(group(text, &m, 1))?),
                    _ => flat.push(text.clone()),
                }
            }
            sts = flat;
        }
        sts = compound(&fold(&sts, scoped), scoped);
        if mixed_ {
            let (s2, new) = word_updates(&sts, counter);
            made.extend(new.clone());
            let mut sc: Vec<Text> = scoped.to_vec();
            sc.extend(new);
            sts = mixed(s2, &sc);
        }
        out.extend(sts.into_iter().map(|t| (false, t)));
        segment.clear();
        Ok(())
    };
    for (is_case, text) in body {
        if *is_case {
            flush(&mut segment, &mut out, &mut made, counter)?;
            out.push((true, text.clone()));
        } else {
            segment.push(text.clone());
        }
    }
    flush(&mut segment, &mut out, &mut made, counter)?;
    Ok((out, made))
}

fn build(source: &[char], part: &View, opening: usize, closing: usize, declared_: &[(Text, Text)], mixed_: bool) -> R<Option<Text>> {
    let clean = &part.clean;
    let Some(groups) = split(clean, opening, closing)? else { return Ok(None) };
    let Some(arms_) = arms(source, clean, &groups)? else { return Ok(None) };
    let mut outside = cat(&[&clean[part.opening + 1..opening], &cs(" "), &clean[closing..part.end]]);
    let original = outside.clone();
    for hit in finditer(&declaration_re(), &original, 0, original.len()) {
        for k in hit[0].unwrap()..hit[1].unwrap() {
            outside[k] = ' ';
        }
    }
    let scoped_ = scoped(&arms_, declared_, &outside);
    let mut counter = 0usize;
    let mut lines: Vec<Text> = vec![];
    for body in &arms_ {
        let used: Vec<Text> = scoped_.iter().filter(|n| body.iter().any(|(c, t)| !*c && words(n).search(t, 0).is_some())).cloned().collect();
        let (mut out, made) = arm_statements(body, &used, mixed_, &mut counter)?;
        let names: Vec<&Text> = used.iter().filter(|n| out.iter().any(|(c, t)| !*c && words(n).search(t, 0).is_some())).collect();
        let mut declarations: Vec<Text> = vec![];
        for n in &names {
            let ty = &declared_.iter().find(|d| d.0 == **n).unwrap().1;
            let ty = super::csource::sub(&re(r"register "), ty, &[]);
            declarations.push(cat(&[&ty, &cs(" "), n, &cs(";")]));
        }
        for m in &made {
            declarations.push(cat(&[&cs("s32 "), m, &cs(";")]));
        }
        while !out.is_empty() && out[0].0 {
            let (_, t) = out.remove(0);
            lines.push(cat(&[&cs("    "), &t]));
        }
        if !declarations.is_empty() {
            lines.push(cs("    {"));
            for d in &declarations {
                lines.push(cat(&[&cs("        "), d]));
            }
        }
        for (is_case, t) in &out {
            lines.push(if *is_case { cat(&[&cs("    "), t]) } else { cat(&[&cs("        "), t]) });
        }
        if !declarations.is_empty() {
            lines.push(cs("    }"));
        }
        lines.push(vec![]);
    }
    Ok(Some(cat(&[&cs("{\n"), &lines.join(&'\n'), &cs("\n}")])))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let declared_ = declared(&part);
    let mut out: Vec<(&'static str, Text)> = vec![];
    let _ = rstrip;
    for hit in finditer(&re(r"\bswitch\s*\("), clean, part.opening + 1, part.end) {
        let Some(head) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(block) = clean.iter().skip(head).position(|&c| c == '{').map(|p| p + head) else { continue };
        if !strip(&clean[head..block]).is_empty() {
            continue;
        }
        let Some(end) = close(clean, block, '{', '}') else { continue };
        for (mixed_, family) in [(false, FAMILY), (true, MIXED)] {
            let Some(body) = build(source, &part, block, end - 1, &declared_, mixed_)? else { continue };
            let text = edit(source, &[(block, end, body)]);
            out.push((family, text.clone()));
            for (_, scoped_text) in parameter_test_scope::variants(&text, name).into_iter().take(SCOPE_LIMIT) {
                out.push((SCOPED, scoped_text));
            }
        }
    }
    Ok(dedup(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "switch_label_arms.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_tail_pointer_temporaries_are_declared_per_arm() {
        let src = "void f(s32 k) {\n    u8 *p;\n    u8 *q;\n    switch (k) {\n    case 1:\n        p = cursor;\n        cursor = p + 8;\n        *p = 1;\n        goto block_9;\n    case 2:\n        p = cursor;\n        cursor = p + 8;\n        *p = 2;\nblock_9:\n        q = cursor;\n        cursor = q + 8;\n        *q = 3;\n        break;\n    }\n}\n";
        let src: Vec<char> = src.chars().collect();
        let out = variants(&src, &"f".chars().collect::<Vec<_>>()).unwrap();
        let text: String = out.iter().find(|(f, _)| *f == FAMILY).unwrap().1.iter().collect();
        assert!(!text.contains("goto"), "{text}");
        assert_eq!(text.matches("u8 * q;").count(), 2, "{text}");
        assert_eq!(text.matches("u8 * p;").count(), 2, "{text}");
    }
}
