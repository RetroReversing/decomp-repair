//! permuter.py: `mutate(source, rng, focus, header)`, one meaning-preserving rewrite of C (statement and declaration
//! order, casts, comparison forms, increment styles, `register`). The Python takes a `random.Random`; the twin takes
//! its integer seed (`Random(seed)`) and draws exactly as `choice` and `sample` do, so a seed gives the same answer.
use super::py_random::Random;
use super::pattern_repairs::{finditer, lstrip};
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
type Lines = Vec<Text>;

const TYPES_32: [&str; 9] = ["int", "unsigned", "unsigned int", "long", "unsigned long", "s32", "u32", "uInt", "uLong"];
const CASTS: [&str; 6] = ["(int)", "(unsigned)", "(s32)", "(u32)", "(uInt)", "(uLong)"];
const TYPEDEFS: [&str; 4] = ["s32", "u32", "uInt", "uLong"];
const TYPE_WORDS: [&str; 13] = ["char", "short", "int", "long", "unsigned", "signed", "float", "double", "void", "const",
    "volatile", "struct", "union"];

fn re(p: &'static str, cell: &'static OnceLock<Regex>) -> &'static Regex {
    cell.get_or_init(|| rx(&[&cs(p)], 0))
}

fn decl_rx() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    re(r"^(\s+)(register\s+)?((?:unsigned\s+|signed\s+)?(?!(?:return|goto|case|else|do|sizeof)\b)\w+)(\s+\**\s*|\s*\*+\s*)(\w+)(\s*(?:=[^;]*)?;)\s*$", &C)
}

type Caps = Vec<Option<usize>>;

fn decl(line: &[char]) -> Option<Caps> {
    decl_rx().match_at(line, 0)
}

fn g(line: &[char], c: &Caps, k: usize) -> Option<Text> {
    if 2 * k + 1 >= c.len() {
        return None;
    }
    match (c[2 * k], c[2 * k + 1]) {
        (Some(a), Some(b)) => Some(line[a..b].to_vec()),
        _ => None,
    }
}

fn gs(line: &[char], c: &Caps, k: usize) -> Text {
    g(line, c, k).unwrap_or_default()
}

fn is(t: &[char], s: &str) -> bool {
    t.iter().copied().eq(s.chars())
}

fn has(t: &[char], c: char) -> bool {
    t.contains(&c)
}

fn strip(t: &[char]) -> &[char] {
    super::pattern_repairs::rstrip(lstrip(t))
}

fn body_bounds(lines: &Lines) -> (usize, usize) {
    let start = lines.iter().position(|l| has(l, '{')).unwrap_or(0);
    let end = lines.iter().rposition(|l| strip(l).first() == Some(&'}')).unwrap_or(lines.len() - 1);
    (start + 1, end)
}

fn stmt_rx() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    re(r"^\s+[^\s{}#][^{}]*;\s*$", &C)
}

fn control_rx() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    re(r"\b(return|break|continue|goto|case|default)\b|^\s*(else|for|while|do|switch)\b", &C)
}

fn set_rx() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    re(r"^\s+(\w+)\s*=(?!=)", &C)
}

fn unsets(lines: &Lines, lo: usize, i: usize) -> bool {
    let Some(first) = set_rx().match_at(&lines[i], 0) else { return false };
    let name = gs(&lines[i], &first, 1);
    let declared = lines[lo..i].iter().any(|l| {
        decl(l).is_some_and(|d| gs(l, &d, 5) == name && !has(&gs(l, &d, 6), '='))
    });
    if !declared {
        return false;
    }
    let name_s: String = name.iter().collect();
    let assigned = rx(&[&cs(&format!(r"(?<![\w.>]){name_s}\s*=(?!=)|(?&)\s*{name_s}\b"))], 0);
    if lines[lo..i].iter().any(|l| assigned.search(l, 0).is_some()) {
        return false;
    }
    let next = &lines[i + 1];
    let after: Text = match set_rx().match_at(next, 0) {
        Some(second) if gs(next, &second, 1) == name => next[second[1].unwrap()..].to_vec(),
        _ => next.clone(),
    };
    rx(&[&cs(&format!(r"(?<![\w.>]){name_s}\b"))], 0).search(&after, 0).is_some()
}

fn indent(l: &[char]) -> &[char] {
    &l[..l.len() - lstrip(l).len()]
}

fn swap_statements(lines: &mut Lines, rng: &mut Random, _known: &BTreeSet<&str>) -> bool {
    let (lo, hi) = body_bounds(lines);
    let mut pairs = vec![];
    for i in lo..hi.saturating_sub(1) {
        if stmt_rx().match_at(&lines[i], 0).is_none() || stmt_rx().match_at(&lines[i + 1], 0).is_none() {
            continue;
        }
        let joined: Text = lines[i].iter().chain(lines[i + 1].iter()).copied().collect();
        if control_rx().search(&joined, 0).is_some() || decl(&lines[i]).is_some() || unsets(lines, lo, i)
            || indent(&lines[i]) != indent(&lines[i + 1])
        {
            continue;
        }
        pairs.push(i);
    }
    if pairs.is_empty() {
        return false;
    }
    let i = pairs[rng.randbelow(pairs.len())];
    lines.swap(i, i + 1);
    true
}

/// `rng.sample(run, 2)` as CPython 3.12 does it.
fn sample2(run: &[usize], rng: &mut Random) -> (usize, usize) {
    let n = run.len();
    if n <= 21 {
        let mut pool = run.to_vec();
        let j = rng.randbelow(n);
        let a = pool[j];
        pool[j] = pool[n - 1];
        let j = rng.randbelow(n - 1);
        (a, pool[j])
    } else {
        let j = rng.randbelow(n);
        let mut k = rng.randbelow(n);
        while k == j {
            k = rng.randbelow(n);
        }
        (run[j], run[k])
    }
}

fn shuffle_declarations(lines: &mut Lines, rng: &mut Random, _known: &BTreeSet<&str>) -> bool {
    let (lo, hi) = body_bounds(lines);
    let mut run = vec![];
    for i in lo..hi {
        if decl(&lines[i]).is_some() && !has(&lines[i], '=') {
            run.push(i);
        } else if !run.is_empty() {
            break;
        }
    }
    if run.len() < 2 {
        return false;
    }
    let (a, b) = sample2(&run, rng);
    lines.swap(a, b);
    true
}

fn declared(name: &str, known: &BTreeSet<&str>) -> bool {
    let n = name.trim_matches(|c| c == '(' || c == ')');
    !TYPEDEFS.contains(&n) || known.contains(n)
}

fn retype_local(lines: &mut Lines, rng: &mut Random, known: &BTreeSet<&str>) -> bool {
    let (lo, hi) = body_bounds(lines);
    let mut cands = vec![];
    for i in lo..hi {
        if let Some(m) = decl(&lines[i]) {
            let ty: String = gs(&lines[i], &m, 3).iter().collect();
            if TYPES_32.contains(&ty.as_str()) && strip(&gs(&lines[i], &m, 4)).is_empty() {
                cands.push(i);
            }
        }
    }
    if cands.is_empty() {
        return false;
    }
    let i = cands[rng.randbelow(cands.len())];
    let m = decl(&lines[i]).unwrap();
    let cur: String = gs(&lines[i], &m, 3).iter().collect();
    let types: Vec<&str> = TYPES_32.iter().copied().filter(|t| *t != cur && declared(t, known)).collect();
    let pick = types[rng.randbelow(types.len())];
    let l = &lines[i];
    let mut out = gs(l, &m, 1);
    out.extend(gs(l, &m, 2));
    out.extend(pick.chars());
    out.extend(gs(l, &m, 4));
    out.extend(gs(l, &m, 5));
    out.extend(gs(l, &m, 6));
    lines[i] = out;
    true
}

fn toggle_register(lines: &mut Lines, rng: &mut Random, _known: &BTreeSet<&str>) -> bool {
    let (lo, hi) = body_bounds(lines);
    let cands: Vec<usize> = (lo..hi).filter(|&i| decl(&lines[i]).is_some()).collect();
    if cands.is_empty() {
        return false;
    }
    let i = cands[rng.randbelow(cands.len())];
    let m = decl(&lines[i]).unwrap();
    let l = &lines[i];
    let mut out = gs(l, &m, 1);
    if g(l, &m, 2).is_none() {
        out.extend("register ".chars());
    }
    out.extend(gs(l, &m, 3));
    out.extend(gs(l, &m, 4));
    out.extend(gs(l, &m, 5));
    out.extend(gs(l, &m, 6));
    lines[i] = out;
    true
}

#[derive(Clone, Copy)]
enum Fix {
    PostIncToAdd,
    AddToPre,
    PreIncToPost,
    PostDecToSub,
    SubToPost,
    Lt,
    Gt,
    Le,
    Ge,
    NotToEq,
    EqToNot,
    NeToBare,
    Cast,
}

fn rewrites() -> &'static Vec<(Regex, Fix)> {
    static C: OnceLock<Vec<(Regex, Fix)>> = OnceLock::new();
    C.get_or_init(|| {
        let p = |s: &str| rx(&[&cs(s)], 0);
        vec![
            (p(r"\b(\w+)\+\+;"), Fix::PostIncToAdd),
            (p(r"\b(\w+) \+= 1;"), Fix::AddToPre),
            (p(r"\+\+(\w+);"), Fix::PreIncToPost),
            (p(r"\b(\w+)--;"), Fix::PostDecToSub),
            (p(r"\b(\w+) -= 1;"), Fix::SubToPost),
            (p(r"\((\w+) < (\w+)\)"), Fix::Lt),
            (p(r"\((\w+) > (\w+)\)"), Fix::Gt),
            (p(r"\((\w+) <= (\w+)\)"), Fix::Le),
            (p(r"\((\w+) >= (\w+)\)"), Fix::Ge),
            (p(r"\(!(\w+)\)"), Fix::NotToEq),
            (p(r"\((\w+) == 0\)"), Fix::EqToNot),
            (p(r"\((\w+) != 0\)"), Fix::NeToBare),
            (p(r"\(\s*(?:unsigned short|unsigned|short|int|s32|u32|uInt|uLong)\s*\)\s*(?=\w)"), Fix::Cast),
        ]
    })
}

fn replacement(fix: Fix, line: &[char], m: &Caps) -> String {
    let a: String = gs(line, m, 1).iter().collect();
    let b: String = if m.len() > 4 { gs(line, m, 2).iter().collect() } else { String::new() };
    match fix {
        Fix::PostIncToAdd => format!("{a} += 1;"),
        Fix::AddToPre => format!("++{a};"),
        Fix::PreIncToPost => format!("{a}++;"),
        Fix::PostDecToSub => format!("{a} -= 1;"),
        Fix::SubToPost => format!("{a}--;"),
        Fix::Lt => format!("({b} > {a})"),
        Fix::Gt => format!("({b} < {a})"),
        Fix::Le => format!("({b} >= {a})"),
        Fix::Ge => format!("({b} <= {a})"),
        Fix::NotToEq => format!("({a} == 0)"),
        Fix::EqToNot => format!("(!{a})"),
        Fix::NeToBare => format!("({a})"),
        Fix::Cast => String::new(),
    }
}

fn rewrite(lines: &mut Lines, rng: &mut Random, _known: &BTreeSet<&str>) -> bool {
    let (lo, hi) = body_bounds(lines);
    let mut options = vec![];
    for i in lo..hi {
        for (k, (r, _)) in rewrites().iter().enumerate() {
            if r.search(&lines[i], 0).is_some() {
                options.push((i, k));
            }
        }
    }
    if options.is_empty() {
        return false;
    }
    let (i, k) = options[rng.randbelow(options.len())];
    let (r, fix) = &rewrites()[k];
    let line = lines[i].clone();
    let matches = finditer(r, &line, 0, line.len());
    let m = &matches[rng.randbelow(matches.len())];
    let mut out = line[..m[0].unwrap()].to_vec();
    out.extend(replacement(*fix, &line, m).chars());
    out.extend_from_slice(&line[m[1].unwrap()..]);
    lines[i] = out;
    true
}

fn is_py_digit(c: char) -> bool {
    crate::unicode::isdecimal(c) || matches!(c, '\u{b2}' | '\u{b3}' | '\u{b9}')
}

fn add_cast(lines: &mut Lines, rng: &mut Random, known: &BTreeSet<&str>) -> bool {
    let (lo, hi) = body_bounds(lines);
    static P: OnceLock<Regex> = OnceLock::new();
    static C: OnceLock<Regex> = OnceLock::new();
    static T: OnceLock<Regex> = OnceLock::new();
    let ptr = re(r"\*\s*(\w+)\s*[;=,)]", &P);
    let pointers: BTreeSet<Text> = lines.iter().flat_map(|l| finditer(ptr, l, 0, l.len()).into_iter().map(|m| gs(l, &m, 1)).collect::<Vec<_>>()).collect();
    let cand = re(r"(?<=[=(,+\-*/&|^ ])(\w+)\b(?!\s*(?:\(|=(?!=)|\+\+|--|\[|\.|->|[-+*/&|^]=|\*+\s*\)))", &C);
    let tail = re(r"\*\s*\)\s*\(?\s*$", &T);
    let mut cands: Vec<(usize, usize)> = vec![];
    for i in lo..hi {
        let line = &lines[i];
        if decl(line).is_some() || !has(line, '=') {
            continue;
        }
        for m in finditer(cand, line, 0, line.len()) {
            let word = gs(line, &m, 1);
            let start = m[0].unwrap();
            if is_py_digit(word[0]) || pointers.contains(&word) {
                continue;
            }
            let w: String = word.iter().collect();
            if TYPE_WORDS.contains(&w.as_str()) || w == "sizeof" || w == "return" {
                continue;
            }
            if tail.search(&line[..start], 0).is_some() {
                continue;
            }
            cands.push((i, start));
        }
    }
    if cands.is_empty() {
        return false;
    }
    let (i, start) = cands[rng.randbelow(cands.len())];
    let casts: Vec<&str> = CASTS.iter().copied().filter(|c| declared(c, known)).collect();
    let pick = casts[rng.randbelow(casts.len())];
    let mut out = lines[i][..start].to_vec();
    out.extend(pick.chars());
    out.extend_from_slice(&lines[i][start..]);
    lines[i] = out;
    true
}

type Mutation = fn(&mut Lines, &mut Random, &BTreeSet<&str>) -> bool;

pub fn mutate(source: &[char], seed: i128, focus: &[char], header: Option<&[char]>) -> Option<Text> {
    let mut rng = Random::from_int(seed);
    let lines: Lines = source.split(|c| *c == '\n').map(|l| l.to_vec()).collect();
    let mut hay = source.to_vec();
    hay.push('\n');
    hay.extend_from_slice(header.unwrap_or(&[]));
    let known: BTreeSet<&str> = TYPEDEFS.iter().copied()
        .filter(|t| rx(&[&cs(&format!(r"\b{t}\b"))], 0).search(&hay, 0).is_some())
        .collect();
    let all: [Mutation; 7] = [swap_statements, shuffle_declarations, retype_local, toggle_register, rewrite, rewrite, add_cast];
    let focus_s: String = focus.iter().collect();
    let preferred: Vec<Mutation> = match focus_s.as_str() {
        "stack" => vec![shuffle_declarations, toggle_register],
        "register" => vec![swap_statements, shuffle_declarations],
        "call" => vec![retype_local, add_cast],
        "constant" => vec![rewrite, add_cast],
        "control" => vec![rewrite, swap_statements],
        _ => vec![],
    };
    let mut pool: Vec<Mutation> = all.to_vec();
    pool.extend(preferred.iter().copied());
    pool.extend(preferred.iter().copied());
    for _ in 0..6 {
        let f = pool[rng.randbelow(pool.len())];
        let mut copy = lines.clone();
        if f(&mut copy, &mut rng, &known) && copy != lines {
            let mut out: Text = vec![];
            for (n, l) in copy.iter().enumerate() {
                if n > 0 {
                    out.push('\n');
                }
                out.extend_from_slice(l);
            }
            return Some(out);
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "permuter.mutate" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let header = if a[3] == "none" { None } else { Some(text(a[3])) };
            let r = mutate(&text(a[0]), int(a[1]) as i128, &text(a[2]), header.as_deref());
            Some(opt(r, |t| s(&t)))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() -> bool {
    py_isspace(' ') || is(&[], "")
}
