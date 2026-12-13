//! statement_interleave.py: move one plain assignment across a few independent neighbours, so a beam can interleave two
//! runs of statements. Complete (no arguments are left to Python).
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, find};
use super::escape;
use super::integer_repair_support::{locals_for, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from};
use crate::pyre::Regex;

type Text = Vec<char>;
type M = Vec<Option<usize>>;

const FAMILY: &str = "statement_interleave";
const REACH: usize = 4;
const LIMIT: usize = 48;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn line_re() -> Regex {
    re_m(&format!(r"^([ \t]+)({IDENT}(?:\s*\.\s*{IDENT})*)\s*=(?!=)\s*([^;\n{{}}]+);[ \t]*$"))
}

fn flush(runs: &mut Vec<Vec<M>>, run: &mut Vec<M>) {
    if run.len() > 1 {
        runs.push(std::mem::take(run));
    } else {
        run.clear();
    }
}

fn runs(clean: &[char], opening: usize, end: usize) -> Vec<Vec<M>> {
    let (mut runs, mut run): (Vec<Vec<M>>, Vec<M>) = (vec![], vec![]);
    let bad_rhs = re(r"\(\s*\)|\w\s*\(|\+\+|--");
    let bad_line = re(r"\b(?:return|goto|break|continue|case)\b");
    for m in finditer(&line_re(), clean, opening, end) {
        let rhs = group(clean, &m, 3);
        if bad_rhs.search(rhs, 0).is_some() || bad_line.search(slice(clean, m[0].unwrap(), m[1].unwrap()), 0).is_some() {
            flush(&mut runs, &mut run);
            continue;
        }
        if let Some(last) = run.last() {
            if slice(clean, last[1].unwrap(), m[0].unwrap()) != ['\n'] || group(clean, &m, 1) != group(clean, last, 1) {
                flush(&mut runs, &mut run);
            }
        }
        run.push(m);
    }
    flush(&mut runs, &mut run);
    runs
}

fn root(t: &[char]) -> Text {
    let m = re(IDENT).match_at(t, 0).unwrap();
    t[..m[1].unwrap()].to_vec()
}

fn names(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn independent(clean: &[char], a: &M, b: &M) -> bool {
    let (ta, tb) = (group(clean, a, 2), group(clean, b, 2));
    let (ra, rb) = (root(ta), root(tb));
    ra != rb
        && !names(group(clean, b, 3)).contains(&ra)
        && !names(group(clean, a, 3)).contains(&rb)
        && !names(&tb[rb.len()..]).contains(&ra)
        && !names(&ta[ra.len()..]).contains(&rb)
}

fn increment_reset(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(String, Text)> {
    let body = slice(clean, opening + 1, end);
    let pattern = re_m(&format!(r"^([ \t]+)({IDENT})\+\+;(\s*)\1({IDENT})\s*=\s*0;[ \t]*$"));
    let full = re_m(&format!(r"\A(?:([ \t]+)({IDENT})\+\+;(\s*)\1({IDENT})\s*=\s*0;[ \t]*)\Z"));
    let mut result = vec![];
    for m in pattern.find_all(body) {
        let counter = group(body, &m, 2).to_vec();
        let flag = group(body, &m, 4).to_vec();
        if counter == flag {
            continue;
        }
        let prefix = rstrip(slice(body, 0, m[0].unwrap()));
        if let Some(&last) = prefix.last() {
            if !";{}:".contains(last) {
                continue;
            }
        }
        let mut ok = true;
        for var in [&counter, &flag] {
            let ve = esc(var);
            let decl = re(&format!(r"(?:^|[;{{}}])\s*(?:s32|u32|int|long|unsigned\s+int)\s+{ve}\s*;")).find_all(body);
            let shadows = re(&format!(
                r"(?:^|[;{{}}])\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT}\s+{ve}\s*(?:[;=\[])"
            ))
            .find_all(body)
            .len();
            if decl.len() != 1 || shadows != 1 || decl[0][1].unwrap() > m[0].unwrap() {
                ok = false;
                break;
            }
            let before = slice(body, 0, decl[0][0].unwrap());
            let opens = before.iter().filter(|&&c| c == '{').count();
            let closes = before.iter().filter(|&&c| c == '}').count();
            if opens != closes || re(&format!(r"(?&)\s*\(*\s*{ve}\b")).search(body, 0).is_some() {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let (a, b) = (opening + 1 + m[0].unwrap(), opening + 1 + m[1].unwrap());
        let original = &source[a..b];
        if full.match_at(original, 0).is_none() {
            continue;
        }
        let indent = group(body, &m, 1);
        let space = group(body, &m, 3);
        let mut replacement = indent.to_vec();
        replacement.extend_from_slice(&flag);
        replacement.extend(cs(" = 0;"));
        replacement.extend_from_slice(space);
        replacement.extend_from_slice(indent);
        replacement.extend_from_slice(&counter);
        replacement.extend(cs("++;"));
        result.push((FAMILY.to_string(), [&source[..a], &replacement[..], &source[b..]].concat()));
    }
    result
}

fn defer_counter_reset(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut joined = source.to_vec();
    joined.push('\n');
    joined.extend_from_slice(header);
    let defines = re_m(&format!(r"^\s*#\s*define[ \t]+({IDENT})"));
    let mut macros: Vec<Text> = defines.find_all(&joined).iter().map(|m| group(&joined, m, 1).to_vec()).collect();
    for k in ["if", "for", "while", "switch", "return", "sizeof", "asm", "__asm__"] {
        macros.push(cs(k));
    }
    let decls = locals_for(&part);
    let mut result = vec![];
    for reset in finditer(&line_re(), &part.clean, part.opening + 1, part.end) {
        let counter = group(&part.clean, &reset, 2).to_vec();
        let decl = decls.iter().rev().find(|d| d.name(&part) == &counter[..]);
        let (rs, re_) = (reset[0].unwrap(), reset[1].unwrap());
        let Some(decl) = decl else { continue };
        let ce = esc(&counter);
        if group(&part.clean, &reset, 3) != ['0']
            || decl.end > rs
            || macros.contains(&counter)
            || re(&format!(r"(?&)\s*\(*\s*{ce}\b")).search(part.body(), 0).is_some()
            || re(&format!(r"\b{ce}\s*(?:\+\+|\+=\s*1\s*;)")).search(slice(&part.clean, re_, part.end), 0).is_none()
        {
            continue;
        }
        let last = rstrip(slice(&part.clean, part.opening, rs)).last().copied().unwrap();
        if !";{}:".contains(last) {
            continue;
        }
        let declared_in = block_path(&part, decl.start);
        let at_reset = block_path(&part, rs);
        if at_reset.get(..declared_in.len()) != Some(&declared_in[..]) {
            continue;
        }
        let indent = esc(group(&part.clean, &reset, 1));
        let call = re(&format!(r"\n{indent}({IDENT})\s*\([^;{{}}\n]*\);[ \t]*"));
        let truncated = slice(&part.clean, 0, part.end);
        let mut ends = vec![];
        let mut end = re_;
        for _ in 0..REACH {
            let Some(next_call) = call.match_at(truncated, end) else { break };
            let (ns, ne) = (next_call[0].unwrap(), next_call[1].unwrap());
            if part.clean.get(ne) != Some(&'\n') {
                break;
            }
            if names(&truncated[ns..ne]).iter().any(|n| macros.contains(n) || *n == counter) {
                break;
            }
            end = ne;
            ends.push(end);
        }
        for &end in ends.iter().rev() {
            if re(r"/[*/]").search(slice(source, rs, end), 0).is_some() {
                continue;
            }
            let text: Text = [&source[..rs], slice(source, re_ + 1, end), &['\n'], slice(source, rs, re_), slice_from(source, end)].concat();
            result.push((FAMILY.to_string(), text));
        }
    }
    result
}

/// `variants(source, name, arch='mips', asm='', header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], _asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    if arch != cs("mips") {
        return vec![];
    }
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    if re_m(r"^\s*#").search(slice(&clean, span.0, span.1), 0).is_some() {
        return vec![];
    }
    let mut targeted = defer_counter_reset(source, name, header);
    targeted.extend(increment_reset(source, &clean, opening, span.1));
    if re(r"\bvolatile\b").search(slice(&clean, span.0, span.1), 0).is_some() {
        targeted.truncate(LIMIT);
        return targeted;
    }
    let mut per_run: Vec<Vec<(String, Text)>> = vec![];
    for run in runs(&clean, opening, span.1) {
        let mut result = vec![];
        let lines: Vec<Text> = run.iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        for i in 0..run.len() {
            for step in [-1isize, 1] {
                for distance in 1..=REACH as isize {
                    let j = i as isize + step * distance;
                    if j < 0 || j >= run.len() as isize {
                        break;
                    }
                    let j = j as usize;
                    let crossed = &run[i.min(j)..=i.max(j)];
                    if crossed.iter().enumerate().any(|(k, m)| i.min(j) + k != i && !independent(&clean, &run[i], m)) {
                        break;
                    }
                    let mut order: Vec<usize> = (0..run.len()).collect();
                    let moved = order.remove(i);
                    order.insert(j, moved);
                    let text: Text = order.iter().map(|&k| lines[k].clone()).collect::<Vec<_>>().join(&'\n');
                    let child = [&source[..run[0][0].unwrap()], &text[..], &source[run[run.len() - 1][1].unwrap()..]].concat();
                    result.push((FAMILY.to_string(), child));
                }
            }
        }
        per_run.push(result);
    }
    // round-robin across the runs, so a function with many of them does not spend the cap on the first
    let mut result = targeted;
    let longest = per_run.iter().map(|r| r.len()).max().unwrap_or(0);
    for k in 0..longest {
        for r in &per_run {
            if k < r.len() {
                result.push(r[k].clone());
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in result {
        if item.1 != source && !unique.iter().any(|u| u.1 == item.1) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_interleave.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
