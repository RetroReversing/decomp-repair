//! switch_join_arms.py: which switch arm carries a shared join block, where the arms sit, and which constants the joining arms assign.
//! `ni`: a case label `switch_tables::value` cannot read the way Python does (see that module), or a value beyond 2^100.
use super::integer_repair_support::{view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice};
use super::switch_tables::{label_re, value, Err as ValueErr, BIG};
use super::wave3_m_util::{fullmatch, rstrip, strip};
use super::cs;

type Text = Vec<char>;
type Tables = Vec<(i128, Vec<i128>)>;
const LIMIT: usize = 48;
const LITERAL: &str = r"(?:-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|'(?:\\.|[^'\\])')";

fn count(t: &[char], c: char) -> usize { t.iter().filter(|&&x| x == c).count() }
fn balanced(t: &[char]) -> bool { count(t, '{') == count(t, '}') }
fn g(t: &[char]) -> String { t.iter().collect() }

/// `value(label)` with `Python raises` split: Ok(n), Skip (ValueError/SyntaxError/TypeError), Ni.
enum Val { Ok(i128), Skip, Ni }
fn val(t: &[char]) -> Val {
    match value(t) {
        Ok(n) if n.abs() >= BIG => Val::Ni,
        Ok(n) => Val::Ok(n),
        Err(ValueErr::Unsupported) => Val::Ni,
        Err(_) => Val::Skip,
    }
}

/// `_terminal`: the start and the goto label of the final statement when it leaves the arm for good.
fn terminal(clean: &[char]) -> Option<(usize, Option<Text>)> {
    let text = rstrip(clean);
    let hit = re(&format!(r"(?:\bbreak|\bcontinue|\breturn\b[^;{{}}]*|\bgoto\s+({IDENT}))\s*;\s*$")).search(text, 0)?;
    let start = hit[0].unwrap();
    let before = rstrip(&text[..start]);
    if (!before.is_empty() && !";{}:".contains(*before.last().unwrap())) || !balanced(&text[..start]) { return None; }
    let label = if hit[2].is_some() { Some(group(text, &hit, 1).to_vec()) } else { None };
    Some((start, label))
}

type Arm = (usize, usize, Vec<Option<i128>>);

/// `_switches`: each switch's (brace, end, arms); `Err` for a `ni`.
fn switches(part: &View) -> Result<Vec<(usize, usize, Vec<Arm>)>, ()> {
    let clean = &part.clean;
    let mut found = vec![];
    let region = slice(clean, part.opening, part.end);
    'switch: for sw in finditer(&re(r"\bswitch\s*\("), region, 0, region.len()) {
        let Some(condition) = close_paren(clean, part.opening + sw[1].unwrap() - 1) else { continue };
        if condition == 0 { continue; }
        let gap = slice(clean, condition, part.end);
        let lead = gap.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        let brace = condition + lead;
        if clean.get(brace) != Some(&'{') { continue; }
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        if end == 0 { continue; }
        let inside = slice(clean, brace + 1, end - 1);
        let labels: Vec<_> = finditer(label_re(), &part.source, brace + 1, end - 1).into_iter().filter(|h| {
            let s = h[0].unwrap();
            balanced(slice(clean, brace + 1, s)) && ["case", "defa"].contains(&g(slice(clean, s, s + 4)).as_str())
        }).collect();
        let every = finditer(&re(r"\b(?:case|default)\b"), inside, 0, inside.len()).into_iter()
            .filter(|h| balanced(&inside[..h[0].unwrap()])).count();
        if labels.len() != every || labels.len() < 2 || !strip(slice(clean, brace + 1, labels[0][0].unwrap())).is_empty() { continue; }
        let (mut arms, mut start, mut numbers): (Vec<Arm>, usize, Vec<Option<i128>>) = (vec![], labels[0][0].unwrap(), vec![]);
        for (index, label) in labels.iter().enumerate() {
            if label[2].is_none() {
                numbers.push(None);
            } else {
                match val(group(&part.source, label, 1)) {
                    Val::Ok(n) => numbers.push(Some(n)),
                    Val::Skip => continue 'switch,
                    Val::Ni => return Err(()),
                }
            }
            let stop = if index + 1 < labels.len() { labels[index + 1][0].unwrap() } else { end - 1 };
            if !strip(slice(clean, label[1].unwrap(), stop)).is_empty() {
                arms.push((start, stop, std::mem::take(&mut numbers)));
                start = stop;
            }
        }
        if !numbers.is_empty() || arms.len() < 2 || arms.len() > 6 { continue; }
        found.push((brace, end, arms));
    }
    Ok(found)
}

fn joins(clean: &[char], arm: (usize, usize)) -> Vec<(Text, usize)> {
    let text = slice(clean, arm.0, arm.1);
    let mut found = vec![];
    for hit in finditer(&re(&format!(r"(?<![\w$.])({IDENT})\s*:(?!:)")), text, 0, text.len()) {
        let s = hit[0].unwrap();
        let lab = group(text, &hit, 1);
        if g(lab) == "case" || g(lab) == "default" || !balanced(&text[..s]) { continue; }
        let before = rstrip(&text[..s]);
        if !before.is_empty() && !";{}:".contains(*before.last().unwrap()) { continue; }
        found.push((lab.to_vec(), s));
    }
    found
}

fn goto_end(clean: &[char], arm: (usize, usize), label: &[char]) -> Option<usize> {
    let (start, l) = terminal(slice(clean, arm.0, arm.1))?;
    if l.as_deref() == Some(label) { Some(start) } else { None }
}

fn permutations(items: &mut Vec<usize>, k: usize, out: &mut Vec<Vec<usize>>, used: &mut Vec<bool>, n: usize) {
    if k == n { out.push(items.clone()); return; }
    for i in 0..n {
        if !used[i] {
            used[i] = true;
            items.push(i);
            permutations(items, k + 1, out, used, n);
            items.pop();
            used[i] = false;
        }
    }
}

fn orders(n: usize, wanted: &dyn Fn(&[usize]) -> bool) -> Vec<Vec<usize>> {
    let mut every: Vec<Vec<usize>> = vec![];
    if n <= 4 {
        permutations(&mut vec![], 0, &mut every, &mut vec![false; n], n);
    } else {
        every.push((0..n).collect());
        for r in 1..n { every.push((r..n).chain(0..r).collect()); }
        every.push((0..n).rev().collect());
    }
    every.into_iter().filter(|o| wanted(o)).collect()
}

fn addresses(tables: &Tables, arms: &[(usize, usize, Vec<Option<i128>>, bool)], nested: &[i128]) -> Option<(Vec<Option<i128>>, i128)> {
    for (low, targets) in tables {
        if targets.len() < 2 { continue; }
        // Counter.most_common(1): the first-seen of the most frequent targets
        let mut best: Option<(i128, usize)> = None;
        let mut seen: Vec<i128> = vec![];
        for t in targets { if !seen.contains(t) { seen.push(*t); } }
        for t in &seen {
            let c = targets.iter().filter(|x| *x == t).count();
            if best.map_or(true, |(_, bc)| c > bc) { best = Some((*t, c)); }
        }
        let common = best.unwrap().0;
        let entry = |n: i128| -> Option<i128> {
            if *low <= n && n < *low + targets.len() as i128 { Some(targets[(n - *low) as usize]) } else { None }
        };
        let mut result = vec![];
        for (_, _, numbers, bare) in arms {
            let known: Vec<Option<i128>> = numbers.iter().flatten().map(|&n| entry(n)).collect();
            if *bare || known.is_empty() || known.iter().any(|k| k.is_none()) { result.push(None); }
            else { result.push(known.iter().map(|k| k.unwrap()).min()); }
        }
        let wanted: Vec<Option<i128>> = nested.iter().map(|&n| entry(n)).collect();
        if wanted.is_empty() || wanted.iter().any(|w| w.is_none()) || wanted.iter().any(|w| *w == Some(common)) { continue; }
        return Some((result, wanted.iter().map(|w| w.unwrap()).min().unwrap()));
    }
    None
}

fn bare(clean: &[char]) -> bool {
    fullmatch(&[&cs(r"\s*(?:(?:case\s+[^:]+|default)\s*:\s*)*(?:break|return\b[^;{}]*)\s*;\s*")], 0, clean).is_some()
}

fn host_variants(part: &View, arms: &[Arm], tables: &Tables) -> Result<Vec<(Text, Text)>, ()> {
    let (source, clean) = (&part.source, &part.clean);
    let chunks: Vec<Text> = arms.iter().map(|(a, b, _)| slice(source, *a, *b).to_vec()).collect();
    let decl = re(&format!(r"\b(?:{INTEGER}|void|float|double)\s*\**\s*{IDENT}\s*[=;\[,]"));
    if arms.iter().any(|(a, b, _)| decl.search(slice(clean, *a, *b), 0).is_some()) { return Ok(vec![]); }
    let mut results = vec![];
    for (host, arm) in arms.iter().enumerate() {
        for (label, at) in joins(clean, (arm.0, arm.1)) {
            let core = rstrip(&chunks[host]).to_vec();
            let block = core[at..].to_vec();
            let tail = slice(clean, arm.0 + at, arm.1);
            if terminal(tail).is_none() || decl.search(tail, 0).is_some() { continue; }
            let mut nested = vec![];
            for hit in finditer(label_re(), source, arm.0 + at, arm.1) {
                if hit[2].is_some() {
                    let between = slice(clean, arm.0 + at, hit[0].unwrap());
                    if count(between, '{') > count(between, '}') {
                        match val(group(source, &hit, 1)) { Val::Ok(n) => nested.push(n), _ => return Err(()) }
                    }
                }
            }
            for (other, grp) in arms.iter().enumerate() {
                if other == host { continue; }
                let Some(goto) = goto_end(clean, (grp.0, grp.1), &label) else { continue };
                let mut keep = chunks.clone();
                let moved = rstrip(&chunks[other]).to_vec();
                let mut k = moved[..goto].to_vec();
                k.extend(&block);
                k.extend(&chunks[other][moved.len()..]);
                keep[other] = k;
                let mut h = core[..at].to_vec();
                h.extend(cs(&format!("goto {};", g(&label))));
                h.extend(&chunks[host][core.len()..]);
                keep[host] = h;
                let mut wanted_fn: Box<dyn Fn(&[usize]) -> bool> = Box::new(|_| true);
                if !tables.is_empty() {
                    let ar: Vec<_> = arms.iter().map(|(a, b, n)| (*a, *b, n.clone(), bare(slice(clean, *a, *b)))).collect();
                    if let Some((addrs, entry)) = addresses(tables, &ar, &nested) {
                        let below: Vec<i128> = addrs.iter().flatten().copied().filter(|&i| i < entry).collect();
                        if below.is_empty() || addrs[other] != below.iter().max().copied() { continue; }
                        let placed: Vec<usize> = addrs.iter().enumerate().filter(|(_, a)| a.is_some()).map(|(i, _)| i).collect();
                        wanted_fn = Box::new(move |order: &[usize]| {
                            let ranks: Vec<usize> = order.iter().copied().filter(|i| placed.contains(i)).collect();
                            ranks.windows(2).all(|w| addrs[w[0]] <= addrs[w[1]])
                        });
                    }
                }
                for order in orders(arms.len(), &*wanted_fn) {
                    let mut text = slice(source, 0, arms[0].0).to_vec();
                    for i in &order { text.extend(&keep[*i]); }
                    text.extend(slice(source, arms.last().unwrap().1, usize::MAX));
                    results.push((cs("switch_join_host"), text));
                }
            }
        }
    }
    Ok(results)
}

fn value_variants(part: &View, arms: &[Arm]) -> Vec<(Text, Text)> {
    let (source, clean) = (&part.source, &part.clean);
    let assign = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({LITERAL})\s*;\s*$"));
    let mut feeds: Vec<(Text, Vec<(usize, Text, usize, usize)>)> = vec![];
    for (index, arm) in arms.iter().enumerate() {
        let cleaned = slice(clean, arm.0, arm.1);
        let mut stops = joins(clean, (arm.0, arm.1));
        if let Some((s, Some(l))) = terminal(cleaned) { if !l.is_empty() { stops.push((l, s)); } }
        for (label, at) in stops {
            let pre = slice(cleaned, 0, at);
            if let Some(hit) = assign.search(pre, 0) {
                if balanced(&pre[..hit[0].unwrap()]) {
                    let item = (index, group(pre, &hit, 1).to_vec(), arm.0 + hit[4].unwrap(), arm.0 + hit[5].unwrap());
                    if let Some(f) = feeds.iter_mut().find(|(k, _)| *k == label) { f.1.push(item); } else { feeds.push((label, vec![item])); }
                }
            }
        }
    }
    let mut results = vec![];
    for (_, grp) in &feeds {
        for first in 0..grp.len() {
            for second in first + 1..grp.len() {
                let (a, name_a, sa, ea) = &grp[first];
                let (b, name_b, sb, eb) = &grp[second];
                if a == b || name_a != name_b || slice(source, *sa, *ea) == slice(source, *sb, *eb) { continue; }
                let mut edits = vec![(*sa, *ea, slice(source, *sb, *eb).to_vec()), (*sb, *eb, slice(source, *sa, *ea).to_vec())];
                edits.sort();
                let mut text = source.to_vec();
                for (s, e, r) in edits.iter().rev() {
                    let mut out = slice(&text, 0, *s).to_vec();
                    out.extend(r);
                    out.extend(slice(&text, *e, usize::MAX));
                    text = out;
                }
                results.push((cs("switch_join_values"), text));
            }
        }
    }
    results
}

/// `variants(source, name, tables=())`.
pub fn variants(source: &[char], name: &[char], tables: &Tables) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let mut results: Vec<(Text, Text)> = vec![];
    for (_, _, arms) in switches(&part).ok()? {
        results.extend(host_variants(&part, &arms, tables).ok()?);
        results.extend(value_variants(&part, &arms));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for item in results { if !out.contains(&item) { out.push(item); } }
    Some(out.into_iter().filter(|i| i.1 != source).take(LIMIT).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_join_arms.variants" => {
            let tables: Tables = if a.len() > 2 {
                items(a[2]).into_iter().map(|t| {
                    let it = items(t);
                    (int(it[0]) as i128, items(it[1]).into_iter().map(|x| int(x) as i128).collect())
                }).collect()
            } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &tables) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
