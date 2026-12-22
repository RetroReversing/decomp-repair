//! disjoint_scalar_merge.py: two integer locals that are never live together, written as one variable.
use super::integer_repair_support::{edit, view, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const LIMIT: usize = 10;
const ID: &str = r"[A-Za-z_]\w*";

/// `_python_match(text, at)`: the index of the bracket closing the one at `at` (`(`/`{` against `)`/`}`), `None` when none.
fn pmatch(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for p in at..text.len() {
        depth += (text[p] == '(' || text[p] == '{') as i64;
        depth -= (text[p] == ')' || text[p] == '}') as i64;
        if depth == 0 { return Some(p); }
    }
    None
}

/// `str` truthiness of an index (`if close` in the Python): `None` and 0 are false.
fn truthy(v: Option<usize>) -> Option<usize> { v.filter(|&x| x != 0) }

/// `_loops(clean, opening, end)`: the span of every loop, `None` when one has no braces. `stop` of `None` inside means the
/// Python's `None` stop (it makes the whole answer `None`).
pub(crate) fn loops(clean: &[char], opening: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let mut spans: Vec<(usize, Option<usize>)> = vec![];
    let kinds = re(r"\b(for|while|do)\b");
    let brace = re(r"\s*\{");
    let tail_re = re(r"\s*while\s*\(");
    let head_re = re(r"\s*\(");
    let after_re = re(r"\s*(\{|;)");
    for hit in finditer(&kinds, clean, opening + 1, end) {
        let at = hit[1].unwrap();
        let kind: String = group(clean, &hit, 1).iter().collect();
        if kind == "do" {
            let Some(body) = brace.match_at(clean, at) else { return None };
            let close = truthy(pmatch(clean, body[1].unwrap() - 1));
            let tail = close.and_then(|c| tail_re.match_at(clean, c + 1));
            let stop = tail.and_then(|t| truthy(pmatch(clean, t[1].unwrap() - 1)));
            spans.push((hit[0].unwrap(), stop.map(|s| s + 1)));
            continue;
        }
        let Some(head) = head_re.match_at(clean, at) else { return None };
        let Some(close) = pmatch(clean, head[1].unwrap() - 1) else { return None };
        let after = after_re.match_at(clean, close + 1);
        let semicolon = after.as_ref().map_or(true, |a| clean[a[2].unwrap()] == ';');
        if semicolon {
            if after.is_some()
                && tail_re.match_at(clean, hit[0].unwrap()).is_some()
                && super::pattern_repairs::rstrip(slice(clean, 0, hit[0].unwrap())).last() == Some(&'}')
            {
                continue;
            }
            return None;
        }
        let after = after.unwrap();
        let stop = truthy(pmatch(clean, after[3].unwrap() - 1));
        spans.push((hit[0].unwrap(), stop.map(|s| s + 1)));
    }
    if spans.iter().any(|(_, s)| s.is_none()) { return None; }
    Some(spans.into_iter().map(|(a, b)| (a, b.unwrap())).collect())
}

struct Decl {
    indent: Text,
    ty: Text,
    names: Text,
    start: usize,
    end: usize,
}

/// m2c's name for a local read off its stack home: `sp3C`.
fn home_name(name: &[char]) -> bool {
    name.len() > 2 && name.starts_with(&['s', 'p']) && name[2..].iter().all(char::is_ascii_hexdigit)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    if re(r"\b(?:goto|switch|asm|volatile)\b|\b\w+\s*:(?!:)\s*[;\n]").search(body, 0).is_some() { return vec![]; }
    let decl_re = re_m(&format!(r"^([ \t]*)({INTEGER})\s+({ID}(?:\s*,\s*{ID})*)\s*;[ \t]*$"));
    let id = re(ID);
    let mut declared: Vec<(Text, usize)> = vec![]; // local -> index into decls (the last declaration wins)
    let mut decls: Vec<Decl> = vec![];
    let mut kinds: Vec<Text> = vec![];
    for hit in finditer(&decl_re, clean, part.opening + 1, part.end) {
        let names = group(clean, &hit, 3).to_vec();
        let (s, e) = span(&hit, 0);
        decls.push(Decl { indent: group(clean, &hit, 1).to_vec(), ty: group(clean, &hit, 2).to_vec(), names: names.clone(), start: s, end: e });
        let k = decls.len() - 1;
        for m in id.find_all(&names) {
            let local = names[m[0].unwrap()..m[1].unwrap()].to_vec();
            match declared.iter_mut().find(|(n, _)| *n == local) { Some(e) => e.1 = k, None => declared.push((local, k)) }
        }
    }
    let _ = &mut kinds;
    if declared.len() < 2 { return vec![]; }
    let Some(spans) = loops(clean, part.opening, part.end) else { return vec![] };
    let declarations: Vec<(usize, usize)> = declared.iter().map(|(_, k)| (decls[*k].start, decls[*k].end)).collect();
    let inner = slice(clean, part.opening + 1, part.end);
    let mut refs: Vec<Vec<usize>> = vec![];
    for (local, _) in &declared {
        let pat = re(&format!(r"(?<![\w.]){}\b", escape(local).iter().collect::<String>()));
        let v: Vec<usize> = finditer(&pat, inner, 0, inner.len()).iter().map(|m| m[0].unwrap() + part.opening + 1)
            .filter(|&at| !declarations.iter().any(|&(s, e)| s <= at && at < e)).collect();
        refs.push(v);
    }
    let mut order: Vec<usize> = (0..declared.len()).collect();
    order.sort_by_key(|&i| refs[i].iter().copied().min().unwrap_or(1_000_000_000));
    let mut out: Vec<(isize, Text)> = vec![];
    for (index, &keep) in order.iter().enumerate() {
        if refs[keep].is_empty() { continue; }
        for &drop in &order[index + 1..] {
            let (kd, dd) = (&decls[declared[keep].1], &decls[declared[drop].1]);
            if kd.ty != dd.ty || refs[drop].is_empty() || *refs[keep].iter().max().unwrap() >= refs[drop][0] { continue; }
            let first = refs[drop][0];
            let ls = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let line = &clean[ls..first];
            let assign = re(&format!(r"{}\s*=(?!=)", escape(&declared[drop].0).iter().collect::<String>()));
            if !super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(line)).is_empty() || assign.match_at(clean, first).is_none() { continue; }
            if spans.iter().any(|&(s, e)| s <= first && first < e && refs[keep].iter().any(|&at| s <= at && at < e)) { continue; }
            let distance = first as isize - *refs[keep].iter().max().unwrap() as isize;
            // Either name can survive: the accesses are the same. Where only the later one is named for its stack home
            // (`sp3C`), that one is offered too, first: IDO -O1 gives homes downwards in declaration order, so which
            // declaration stays decides where the merged variable lives.
            let mut survivors = vec![(keep, drop)];
            if home_name(&declared[drop].0) && !home_name(&declared[keep].0) { survivors.insert(0, (drop, keep)); }
            for (stays, goes) in survivors {
            let dd = &decls[declared[goes].1];
            let gone = &declared[goes].0;
            let mut edits: Vec<Edit> = refs[goes].iter().map(|&at| (at, at + gone.len(), declared[stays].0.clone())).collect();
            let listed: Vec<Text> = id.find_all(&dd.names).iter().map(|m| dd.names[m[0].unwrap()..m[1].unwrap()].to_vec()).filter(|l| l != gone).collect();
            let replacement: Text = if listed.is_empty() { vec![] } else {
                let mut r = dd.indent.clone();
                r.extend_from_slice(&dd.ty);
                r.push(' ');
                for (i, l) in listed.iter().enumerate() { if i > 0 { r.extend(cs(", ")); } r.extend_from_slice(l); }
                r.push(';');
                r
            };
            edits.push((dd.start, dd.end + if listed.is_empty() { 1 } else { 0 }, replacement));
            out.push((distance, edit(source, &edits)));
            }
        }
    }
    out.sort_by_key(|(d, _)| *d);
    let mut seen: Vec<Text> = vec![];
    for (_, t) in out { if !seen.contains(&t) { seen.push(t); } }
    seen.truncate(LIMIT);
    seen.into_iter().map(|t| (cs("disjoint_scalar_merge"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "disjoint_scalar_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_the_home_named_local_as_the_survivor_too() {
        let src = "void f(void) {\n    s32 sp3C;\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        use(i);\n    }\n    sp3C = count();\n    use(sp3C);\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(!out[0].contains("s32 i;") && out[0].contains("for (sp3C = 0; sp3C < 4; sp3C++)"), "{out:?}");
        assert!(!out[1].contains("s32 sp3C;") && out[1].contains("i = count();"), "{out:?}");
    }
}
