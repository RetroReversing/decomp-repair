//! target_call_order_repairs.py: calls to one function written in the order the target makes them, read from which
//! field each passes first. `variants(source, name, asm)`; `None`: Python raises on an offset such as `010`
//! (`int(.., 0)`), keep the Python.
use super::csource::{blank, find, splitlines, sub_with};
use super::default_alias_label_reset::int0;
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "target_call_order";
const IDENT: &str = r"[A-Za-z_]\w*";
const OFFSET: &str = r"(0x[0-9A-Fa-f]+|\d+)";

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_target_offsets(asm, callee)`: the offset loaded into `$a0` before each `jal callee`, in the target's order.
/// `None`: Python raises (`int(.., 0)`).
fn target_offsets(asm: &[char], callee: &[char]) -> Option<Vec<Option<i128>>> {
    let load = re(&format!(r"lw\s+\$a0,\s*{OFFSET}\(\$\w+\)"));
    let jal = re(&format!(r"jal\s+{}\b", escape(callee).iter().collect::<String>()));
    let (mut found, mut last) = (vec![], None);
    for line in splitlines(asm) {
        // `line.split('*/')[-1]`: after the last `*/`
        let mut at = 0;
        let mut k = 0;
        while k + 1 < line.len() {
            if line[k] == '*' && line[k + 1] == '/' {
                at = k + 2;
                k += 2;
            } else {
                k += 1;
            }
        }
        let line = strip(&line[at..]);
        if let Some(hit) = load.match_at(line, 0) {
            last = Some(int0(group(line, &hit, 1))?);
        }
        if jal.match_at(line, 0).is_some() {
            found.push(last);
            last = None;
        }
    }
    Some(found)
}

/// `_first_offset(args)`: `None` (outer) = Python raises; `Some(None)` = no offset.
fn first_offset(args: &[Text]) -> Option<Option<i128>> {
    let Some(first) = args.first() else { return Some(None) };
    let tail = re(&format!(r"\+\s*{OFFSET}\s*\)\s*\)\s*$"));
    match tail.search(first, 0) {
        Some(hit) => Some(Some(int0(group(first, &hit, 1))?)),
        None => Some(None),
    }
}

/// `_derive(text, opening, start, stop)`; the outer `None` = Python raises.
fn derive(text: &[char], opening: usize, start: usize, stop: usize) -> Option<Option<Text>> {
    let derived = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\(\s*char\s*\*\s*\)\s*\(\s*({IDENT})\s*\)\s*\+\s*{OFFSET}\s*;"));
    let clean = blank(text);
    let Some(hit) = finditer(&derived, &clean, opening, start).pop() else { return Some(None) };
    let (q, b) = (group(&clean, &hit, 1).to_vec(), group(&clean, &hit, 2).to_vec());
    let k = int0(group(&clean, &hit, 3))?;
    let pat = re(&format!(r"\(char \*\)\({}\) \+ {OFFSET}\)", escape(&b).iter().collect::<String>()));
    let mut failed = false;
    let body = sub_with(&pat, slice(text, start, stop), |t, m| {
        let whole = slice(t, m[0].unwrap(), m[1].unwrap()).to_vec();
        let Some(n) = int0(group(t, m, 1)) else {
            failed = true;
            return whole;
        };
        if n < k {
            return whole;
        }
        let mut out = cs("(char *)(");
        out.extend_from_slice(&q);
        out.extend(cs(") + "));
        out.extend(cs(&if n > k { format!("0x{:x}", n - k) } else { "0".to_string() }));
        out.push(')');
        out
    });
    if failed {
        return None;
    }
    let mut r = slice(text, 0, start).to_vec();
    r.extend(body);
    r.extend_from_slice(slice_from(text, stop));
    Some(Some(r))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let region = slice(&clean, opening, end);
    let statements = finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*\((.*)\);[ \t]*\n")), region, 0, region.len());
    let f = |i: usize| group(region, &statements[i], 1);
    let mut result: Vec<(Text, Text)> = vec![];
    let mut i = 0;
    while i < statements.len() {
        let mut run = vec![i];
        while i + run.len() < statements.len()
            && f(i + run.len()) == f(i)
            && statements[i + run.len()][0].unwrap() == statements[*run.last().unwrap()][1].unwrap()
        {
            run.push(i + run.len());
        }
        i += run.len();
        if run.len() < 2 {
            continue;
        }
        let callee = f(run[0]).to_vec();
        let mut mine = vec![];
        for &j in &run {
            mine.push(first_offset(&split_top_level(group(region, &statements[j], 2)))?);
        }
        let target: Vec<i128> = target_offsets(asm, &callee)?.into_iter().flatten().collect();
        if mine.iter().any(|m| m.is_none()) {
            continue;
        }
        let mine: Vec<i128> = mine.into_iter().flatten().collect();
        let mut uniq = mine.clone();
        uniq.sort();
        uniq.dedup();
        let tgt = &target[..mine.len().min(target.len())];
        let (mut sorted_mine, mut sorted_t) = (mine.clone(), tgt.to_vec());
        sorted_mine.sort();
        sorted_t.sort();
        if uniq.len() != mine.len() || sorted_mine != sorted_t || mine == tgt {
            continue;
        }
        let order: Vec<usize> = tgt.iter().map(|o| run[mine.iter().position(|m| m == o).unwrap()]).collect();
        let (rs, re_) = (statements[run[0]][0].unwrap(), statements[*run.last().unwrap()][1].unwrap());
        let (start, stop) = (opening + rs, opening + re_);
        let mut text = source[..start].to_vec();
        for &j in &order {
            let (a, b) = span(&statements[j], 0);
            text.extend_from_slice(&source[opening + a..opening + b]);
        }
        text.extend_from_slice(&source[stop..]);
        result.push((cs(FAMILY), text.clone()));
        if let Some(d) = derive(&text, opening, start, stop)? {
            if d != text {
                result.push((cs(FAMILY), d));
            }
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "target_call_order_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
