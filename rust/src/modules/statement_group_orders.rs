//! statement_group_orders.py: every order of a small group of neighbouring statements that keeps their dependencies.
//! Complete (`variants`).
use super::integer_repair_support::{edit, view};
use super::line_scan::{lines, Line, KEYWORDS};
use super::pattern_repairs::{group, re};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap, HashSet};

type Text = Vec<char>;
type Names = BTreeSet<Text>;

const FAMILY: &str = "statement_group_order";
const WINDOW: usize = 4;
const LIMIT: usize = 64;
const MOVE: usize = 3;
const PAIR_LIMIT: usize = 96;
const TYPES: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "char", "short", "int", "long", "float", "double",
    "unsigned", "signed", "void", "const", "volatile", "struct", "union", "enum", "register", "static", "extern"];
const DECL: &str = r"^\s*(?:(?:const|volatile|register|unsigned|signed|struct|union|enum)\s+)*[A-Za-z_]\w*[\s*]+([A-Za-z_]\w*)\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;\s*$";

fn strip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..b];
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[a..]
}

fn has(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == &n[..])
}

fn in_list(list: &[&str], w: &[char]) -> bool {
    list.iter().any(|k| cs(k) == w)
}

fn names(text: &[char]) -> Names {
    re(r"[A-Za-z_]\w*")
        .find_all(text)
        .iter()
        .map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|w| !in_list(KEYWORDS, w) && !in_list(TYPES, w))
        .collect()
}

fn locals(part_clean: &[char], opening: usize, body: &[Line]) -> Names {
    let mut found = Names::new();
    let head = &part_clean[..opening];
    let open = head.iter().rposition(|&c| c == '(').map_or(-1, |p| p as isize);
    let close = head.iter().rposition(|&c| c == ')').map_or(-1, |p| p as isize);
    let n = head.len() as isize;
    let a = (open + 1).clamp(0, n) as usize;
    let b = if close < 0 { n - 1 } else { close }.clamp(0, n) as usize;
    let args: &[char] = if a < b { &head[a..b] } else { &[] };
    let ident = re(r"[A-Za-z_]\w*");
    for argument in args.split(|&c| c == ',') {
        let words: Vec<&[char]> = ident.find_all(argument).iter().map(|m| &argument[m[0].unwrap()..m[1].unwrap()]).collect();
        if let Some(last) = words.last() {
            if **last != cs("void")[..] {
                found.insert(last.to_vec());
            }
        }
    }
    let decl = re(DECL);
    for line in body {
        if let Some(m) = decl.match_at(&line.text, 0) {
            if !line.text.contains(&'(') {
                found.insert(group(&line.text, &m, 1).to_vec());
            }
        }
    }
    found
}

fn cursor_pointers(body: &[Line], local: &Names) -> HashMap<Text, Names> {
    let mut found: HashMap<Text, Names> = HashMap::new();
    let r = re(r"^\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;\s*$");
    for line in body {
        if let Some(m) = r.match_at(&line.text, 0) {
            let (a, b) = (group(&line.text, &m, 1).to_vec(), group(&line.text, &m, 2).to_vec());
            if local.contains(&a) && !local.contains(&b) && !in_list(TYPES, &b) {
                found.entry(b).or_default().insert(a);
            }
        }
    }
    found
}

struct Facts {
    writes: Names,
    reads: Names,
    mem_write: bool,
    mem_read: bool,
    advance: Option<(Text, Text)>,
    through: Option<Text>,
}

fn statement(text: &[char], local: &Names, cursors: &HashMap<Text, Names>) -> Option<Facts> {
    let text = strip(text);
    if has(text, "volatile") || has(text, "++") || has(text, "--") {
        return None;
    }
    if re(r"\b(?!sizeof\b|M2C_(?:FIELD|BITWISE)\b)[A-Za-z_]\w*\s*\(").search(text, 0).is_some() || re(DECL).match_at(text, 0).is_some() {
        return None;
    }
    let m = re(r"^([^=;{}]+?)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)\s*([^;{}]+);$").match_at(text, 0)?;
    let lhs_raw = group(text, &m, 1);
    let lhs = strip(lhs_raw);
    let rhs = group(text, &m, 2);
    let compound = re(r"\s*(?:[-+*/%&|^]|<<|>>)=").match_at(&text[lhs_raw.len().min(text.len())..], 0).is_some();
    let plain = fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, lhs).is_some();
    let (writes, mem_write, reads);
    if plain && local.contains(lhs) {
        writes = BTreeSet::from([lhs.to_vec()]);
        mem_write = false;
        let mut r = names(rhs);
        if compound {
            r.insert(lhs.to_vec());
        }
        reads = r;
    } else {
        writes = Names::new();
        mem_write = true;
        let mut r = names(rhs);
        r.extend(names(lhs));
        reads = r;
    }
    let memory = re(r"\*|\[|->|\.");
    let fold = |t: &[char]| -> Text {
        let mut out = vec![];
        let mut i = 0;
        while i < t.len() {
            if t[i] == '*' && i + 1 < t.len() && t[i + 1] == ')' {
                out.push(')');
                i += 2;
            } else {
                out.push(t[i]);
                i += 1;
            }
        }
        out
    };
    let mut mem_read = memory.search(&fold(rhs), 0).is_some() || reads.iter().any(|n| !local.contains(n));
    if mem_write && memory.search(&fold(lhs), 0).is_some() {
        mem_read = true;
    }
    let (mut advance, mut through) = (None, None);
    if !cursors.is_empty() {
        let m2 = fullmatch(&[&cs(r"([A-Za-z_]\w*)\s*\+\s*(?:0[xX][0-9a-fA-F]+|\d+)")], 0, strip(rhs));
        let hit = m2.as_ref().map(|m| group(strip(rhs), m, 1).to_vec());
        if plain && hit.as_ref().is_some_and(|h| cursors.get(lhs).is_some_and(|s| s.contains(h))) {
            advance = Some((lhs.to_vec(), hit.unwrap()));
        } else if !plain {
            let targets: Vec<Text> = names(lhs).into_iter().filter(|n| local.contains(n)).collect();
            if targets.len() == 1 && re(r"^\s*(?:\*|\(|M2C_FIELD)").match_at(lhs, 0).is_some() {
                through = Some(targets[0].clone());
            }
        }
    }
    Some(Facts { writes, reads, mem_write, mem_read, advance, through })
}

fn apart(a: &Facts, b: &Facts) -> bool {
    a.advance.as_ref().is_some_and(|adv| b.through.as_ref() == Some(&adv.1) && !b.reads.contains(&adv.0))
        || b.advance.as_ref().is_some_and(|adv| a.through.as_ref() == Some(&adv.1) && !a.reads.contains(&adv.0))
}

fn depends(a: &Facts, b: &Facts) -> bool {
    let hit = |x: &Names, y: &Names, z: &Names| x.iter().any(|w| y.contains(w) || z.contains(w));
    if hit(&a.writes, &b.reads, &b.writes) || b.writes.iter().any(|w| a.reads.contains(w)) {
        return true;
    }
    if apart(a, b) {
        return false;
    }
    (a.mem_write && (b.mem_write || b.mem_read)) || (b.mem_write && a.mem_read)
}

fn next_permutation(p: &mut [usize]) -> bool {
    let n = p.len();
    if n < 2 {
        return false;
    }
    let mut i = n - 1;
    while i > 0 && p[i - 1] >= p[i] {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    let mut j = n - 1;
    while p[j] <= p[i - 1] {
        j -= 1;
    }
    p.swap(i - 1, j);
    p[i..].reverse();
    true
}

fn orders(facts: &[&Facts]) -> Vec<Vec<usize>> {
    let n = facts.len();
    let mut edges = vec![];
    for i in 0..n {
        for j in i + 1..n {
            if depends(facts[i], facts[j]) {
                edges.push((i, j));
            }
        }
    }
    let mut out = vec![];
    let mut order: Vec<usize> = (0..n).collect();
    loop {
        if !next_permutation(&mut order) {
            break;
        }
        let mut place = vec![0; n];
        for (p, &k) in order.iter().enumerate() {
            place[k] = p;
        }
        if edges.iter().all(|&(i, j)| place[i] < place[j]) {
            out.push(order.clone());
        }
    }
    out
}

fn ends_nl(t: &[char]) -> bool {
    t.last() == Some(&'\n')
}

type Run<'a> = Vec<(&'a Line, Facts)>;

fn moves(run: &Run) -> Vec<(usize, usize, Vec<usize>, usize)> {
    let mut out = vec![];
    for i in 0..run.len() {
        for step in 1..=MOVE {
            for target in [Some(i + step), i.checked_sub(step)] {
                let Some(target) = target else { continue };
                if target >= run.len() {
                    continue;
                }
                let (low, high) = (i.min(target), i.max(target));
                let mut order: Vec<usize> = (low..=high).filter(|&k| k != i).collect();
                if order.iter().any(|&k| depends(&run[i].1, &run[k].1)) {
                    continue;
                }
                order.insert(target - low, i);
                out.push((low, high, order, step));
            }
        }
    }
    out
}

fn texts_of(source: &[char], window: &[(&Line, Facts)]) -> Vec<Text> {
    window
        .iter()
        .map(|(l, _)| {
            let mut t = source[l.start..l.end].to_vec();
            if !ends_nl(&t) {
                t.push('\n');
            }
            t
        })
        .collect()
}

fn pairs(source: &[char], runs: &[Run], seen: &mut HashSet<Text>) -> Vec<(String, Text)> {
    let mut found = vec![];
    for (ri, run) in runs.iter().enumerate() {
        let ms = moves(run);
        for x in 0..ms.len() {
            for y in x + 1..ms.len() {
                let (a, b) = (&ms[x], &ms[y]);
                if a.1 < b.0 || b.1 < a.0 {
                    found.push((a.3 + b.3, ri, a.clone(), b.clone()));
                }
            }
        }
    }
    found.sort_by_key(|item| item.0);
    let mut out = vec![];
    for (_, ri, a, b) in found {
        let run = &runs[ri];
        let mut edits = vec![];
        for (low, high, order, _) in [&a, &b] {
            let window = &run[*low..=*high];
            let (start, end) = (window[0].0.start, window[window.len() - 1].0.end);
            let texts = texts_of(source, window);
            let mut replacement: Text = order.iter().flat_map(|&k| texts[k - low].clone()).collect();
            if !ends_nl(&source[start..end]) {
                replacement.pop();
            }
            edits.push((start, end, replacement));
        }
        let child = edit(source, &edits);
        if child != source && seen.insert(child.clone()) {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= PAIR_LIMIT {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let local = locals(&part.clean, part.opening, &body);
    let cursors = cursor_pointers(&body, &local);
    let mut runs: Vec<Run> = vec![];
    let mut run: Run = vec![];
    for line in &body {
        let facts = if !strip(&line.text).is_empty() { statement(&line.text, &local, &cursors) } else { None };
        match facts {
            Some(f) if run.is_empty() || line.indent() == run[run.len() - 1].0.indent() => {
                run.push((line, f));
                continue;
            }
            f => {
                if run.len() > 1 {
                    runs.push(std::mem::take(&mut run));
                }
                run = match f {
                    Some(f) => vec![(line, f)],
                    None => vec![],
                };
            }
        }
    }
    if run.len() > 1 {
        runs.push(run);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    for size in 2..=WINDOW {
        for run in &runs {
            if run.len() < size {
                continue;
            }
            for first in 0..=run.len() - size {
                let window = &run[first..first + size];
                let (start, end) = (window[0].0.start, window[size - 1].0.end);
                let texts = texts_of(source, window);
                let fs: Vec<&Facts> = window.iter().map(|(_, f)| f).collect();
                for order in orders(&fs) {
                    let mut replacement: Text = order.iter().flat_map(|&k| texts[k].clone()).collect();
                    if !ends_nl(&source[start..end]) {
                        replacement.pop();
                    }
                    let child = edit(source, &[(start, end, replacement)]);
                    if child != source && seen.insert(child.clone()) {
                        out.push((FAMILY.to_string(), child));
                    }
                    if out.len() >= LIMIT {
                        let mut more = pairs(source, &runs, &mut seen);
                        out.append(&mut more);
                        return out;
                    }
                }
            }
        }
    }
    let mut more = pairs(source, &runs, &mut seen);
    out.append(&mut more);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_group_orders.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
