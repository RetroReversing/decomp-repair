//! nested_exit_loop_ladder.py: m2c's two nested loops with an early exit, written as a `do`/`while` inside the outer loop
//! with `return`s. Complete for every argument.
use super::csource::{splitlines, strip, sub};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "nested_exit_loop_ladder";
const FOREVER: &str = r"\b(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))\s*\{";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
/// `pattern.match(text, pos, endpos)`.
fn match_in(r: &Regex, t: &[char], pos: usize, end: usize) -> Option<Vec<Option<usize>>> {
    let end = end.min(t.len());
    if pos > end {
        return None;
    }
    r.match_at(&t[..end], pos)
}
/// `pattern.search(text, pos, endpos)`.
fn search_in(r: &Regex, t: &[char], pos: usize, end: usize) -> Option<Vec<Option<usize>>> {
    let end = end.min(t.len());
    if pos > end {
        return None;
    }
    r.search(&t[..end], pos)
}

/// (at, condition span, block span, after block, else block span).
type If = (usize, (usize, usize), (usize, usize), usize, Option<(usize, usize)>);

fn parse_if(clean: &[char], hit: &[Option<usize>], end: usize) -> Option<If> {
    let paren = hit[1].unwrap() - 1;
    let after = close(clean, paren, '(', ')')?;
    let opening = match_in(&re(r"\s*\{"), clean, after, end)?;
    let brace = opening[1].unwrap() - 1;
    let done = close(clean, brace, '{', '}')?;
    if done > end {
        return None;
    }
    let mut span = None;
    if let Some(other) = match_in(&re(r"\s*else\s*\{"), clean, done, end) {
        let stop = close(clean, other[1].unwrap() - 1, '{', '}')?;
        span = Some((other[1].unwrap(), stop - 1));
    } else if match_in(&re(r"\s*else\b"), clean, done, end).is_some() {
        return None;
    }
    Some((hit[0].unwrap(), (paren + 1, after - 1), (brace + 1, done - 1), done, span))
}

fn statements(clean: &[char], start: usize, end: usize) -> Vec<If> {
    let (mut found, mut depth, mut at) = (vec![], 0i64, start);
    let if_re = re(r"\bif\s*\(");
    let else_re = re(r"\belse\s*$");
    while at < end {
        let c = clean[at];
        if c == '{' || c == '(' {
            depth += 1;
        } else if c == '}' || c == ')' {
            depth -= 1;
        } else if depth == 0 && c == 'i' {
            if let Some(hit) = match_in(&if_re, clean, at, end) {
                if else_re.search(slice(clean, start, at), 0).is_none() {
                    if let Some(parsed) = parse_if(clean, &hit, end) {
                        at = match parsed.4 {
                            None => parsed.3,
                            Some(e) => e.1 + 1,
                        };
                        found.push(parsed);
                        continue;
                    }
                }
            }
        }
        at += 1;
    }
    found
}

fn negate(condition: &[char]) -> Text {
    let condition = strip(condition);
    let mut flat = condition.to_vec();
    let paren = re(r"\([^()]*\)");
    while paren.search(&flat, 0).is_some() {
        flat = sub(&paren, &flat, &cs("_"));
    }
    let ops = re(r"<<|>>|->|&&|\|\||==|!=|<=|>=|<|>|\?");
    let compares: Vec<Text> = ops
        .find_all(&flat)
        .iter()
        .map(|m| group(&flat, m, 0).to_vec())
        .filter(|op| !["<<", ">>", "->"].iter().any(|x| *op == cs(x)))
        .collect();
    if compares.len() == 1 {
        let op = &compares[0];
        let flipped = match st(op).as_str() {
            "==" => Some("!="),
            "!=" => Some("=="),
            "<" => Some(">="),
            ">=" => Some("<"),
            ">" => Some("<="),
            "<=" => Some(">"),
            _ => None,
        };
        if let Some(flipped) = flipped {
            let mut depth = 0i64;
            for (i, &c) in condition.iter().enumerate() {
                depth += (c == '(') as i64 - (c == ')') as i64;
                if depth == 0 && condition[i..].starts_with(op) {
                    let prev = condition[if i == 0 { condition.len() - 1 } else { i - 1 }];
                    let next = condition.get(i + op.len()).copied();
                    if !"<>-=!".contains(prev) && !matches!(next, Some('<') | Some('>') | Some('=')) {
                        let mut out = condition[..i].to_vec();
                        out.extend(cs(flipped));
                        out.extend_from_slice(&condition[i + op.len()..]);
                        return out;
                    }
                }
            }
        }
    }
    cs(&format!("!({})", st(condition)))
}

struct Found {
    outer: (usize, usize),
    done: usize,
    if_at: usize,
    condition: (usize, usize),
    block: (usize, usize),
    guard_at: usize,
    guard: (usize, usize),
    then: (usize, usize),
    skip: (usize, usize),
    loop_start: usize,
    levels: Vec<((usize, usize), (usize, usize))>,
    step: (usize, usize),
    exit: (usize, usize),
    result: (usize, usize),
    tail: usize,
}

fn body_of(clean: &[char], opening: usize, end: usize) -> Option<Found> {
    let flow = re(r"\b(?:break|continue|goto|return|switch|case)\b");
    let done = close(clean, opening, '{', '}')?;
    let tail = match_in(&re(r"\s*return\b\s*([^;]*);\s*\}"), clean, done, end)?;
    if !strip(slice(clean, tail[1].unwrap(), end)).is_empty() {
        return None;
    }
    let ifs = statements(clean, opening + 1, done - 1);
    let last_if = ifs.last()?;
    if last_if.4.is_some() || fullmatch(&[&cs(r"\s*break\s*;\s*")], 0, slice(clean, last_if.3, done - 1)).is_none() {
        return None;
    }
    let (at, condition, block, _, _) = *last_if;
    let inner_ifs = statements(clean, block.0, block.1);
    let inner = inner_ifs.last()?;
    let other = inner.4?;
    let (guard_at, guard, then) = (inner.0, inner.1, inner.2);
    if !strip(slice(clean, other.1 + 1, block.1)).is_empty() {
        return None;
    }
    let skip_text = slice(clean, other.0, other.1);
    let skip = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*:(?P<step>[^{{}}:?]*?)\bcontinue\s*;\s*"))], 0, skip_text)?;
    if flow.search(group(skip_text, &skip, 2), 0).is_some() {
        return None;
    }
    let forever = re(FOREVER);
    let loops = finditer(&forever, clean, then.0, then.1);
    let lp = loops.first()?;
    let stop = close(clean, lp[1].unwrap() - 1, '{', '}')?;
    if !strip(slice(clean, stop, then.1)).is_empty() {
        return None;
    }
    let label = st(group(skip_text, &skip, 1));
    let goto = re(&format!(r"\bgoto\s+{label}\s*;"));
    if goto.find_all(slice(clean, opening, done)).len() != 1 || goto.find_all(clean).len() != 1 {
        return None;
    }
    let (mut start, mut finish) = (lp[1].unwrap(), stop - 1);
    let mut levels: Vec<((usize, usize), (usize, usize))> = vec![];
    let mut first_level = true;
    let ended = re(&format!(
        r"if\s*\((?P<k>(?:[^;{{}}])*?)\)\s*(?:\{{\s*goto\s+{label}\s*;\s*\}}|goto\s+{label}\s*;)\s*continue\s*;\s*$"
    ));
    let k = ended.names["k"];
    let (step, exit);
    loop {
        let leaf = search_in(&ended, clean, start, finish);
        if let Some(l) = &leaf {
            if !levels.is_empty() {
                step = (start, l[0].unwrap());
                exit = (l[2 * k].unwrap(), l[2 * k + 1].unwrap());
                break;
            }
        }
        let found = statements(clean, start, finish);
        let f = found.last()?;
        if f.4.is_some() || fullmatch(&[&cs(if first_level { r"\s*break\s*;\s*" } else { r"\s*" })], 0, slice(clean, f.3, finish)).is_none() {
            return None;
        }
        levels.push(((start, f.0), f.1));
        start = f.2 .0;
        finish = f.2 .1;
        first_level = false;
    }
    let mut straight = vec![(then.0, lp[0].unwrap()), step];
    straight.extend(levels.iter().map(|l| l.0));
    if straight.iter().any(|&(a, b)| search_in(&flow, clean, a, b).is_some()) {
        return None;
    }
    let step_i = (other.0 + skip[4].unwrap(), other.0 + skip[5].unwrap());
    Some(Found {
        outer: (opening + 1, done - 1),
        done,
        if_at: at,
        condition,
        block,
        guard_at,
        guard,
        then,
        skip: step_i,
        loop_start: lp[0].unwrap(),
        levels,
        step,
        exit,
        result: (tail[2].unwrap(), tail[3].unwrap()),
        tail: tail[1].unwrap(),
    })
}

/// `_literals(clean, source, part, name)`: whether `name` is a local that only takes literals and is only read by the
/// final `return`.
fn literals(clean: &[char], part: &View, name: &[char]) -> bool {
    if fullmatch(&[&cs(IDENT)], 0, name).is_none() {
        return false;
    }
    let n = st(name);
    let body = slice(clean, part.opening, part.end);
    let declared = re_m(&format!(r"^[ \t]*(?:unsigned\s+|signed\s+|register\s+)?(?!return\b){IDENT}\s+\**{n}\s*;[ \t]*\n?")).find_all(body).len();
    let assigned = re(&format!(r"(?<![\w.>&]){n}\s*=\s*-?{NUMBER}\s*;")).find_all(body).len();
    let uses = re(&format!(r"(?<![\w.>]){n}\b")).find_all(body).len();
    declared == 1 && uses == assigned + 2
}

fn indent(body: &[char], depth: i64) -> Text {
    let mut depth = depth;
    let mut lines: Vec<String> = vec![];
    let label = cs(&format!(r"{IDENT}\s*:"));
    for l in splitlines(body) {
        let line = strip(l);
        if line.is_empty() {
            continue;
        }
        let closes = line[0] == '}';
        depth -= closes as i64;
        lines.push(if fullmatch(&[&label], 0, line).is_some() {
            st(line)
        } else {
            format!("{}{}", "    ".repeat(depth.max(0) as usize), st(line))
        });
        depth += line.iter().filter(|&&c| c == '{').count() as i64 - line.iter().filter(|&&c| c == '}').count() as i64 + closes as i64;
    }
    cs(&lines.join("\n"))
}

/// `source[a:b].strip('\n').rstrip()`.
fn ctext(source: &[char], span: (usize, usize)) -> Text {
    let t = slice(source, span.0, span.1);
    let a = t.iter().position(|&c| c != '\n').unwrap_or(t.len());
    let b = t.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
    rstrip(&t[a..b]).to_vec()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let forever = re(FOREVER);
    let mut located: Option<(usize, Found)> = None;
    for hit in finditer(&forever, clean, part.opening, part.end) {
        if let Some(f) = body_of(clean, hit[1].unwrap() - 1, part.end) {
            located = Some((hit[0].unwrap(), f));
            break;
        }
    }
    let Some((hit_start, found)) = located else { return vec![] };
    let text = |span: (usize, usize)| ctext(source, span);
    let result = strip(&text(found.result)).to_vec();
    let nest: Vec<(Text, Text)> = found.levels.iter().map(|(head, (a, b))| (text(*head), strip(slice(source, *a, *b)).to_vec())).collect();
    let heads: Vec<Text> = nest.iter().map(|n| n.0.clone()).collect();
    let (mut value, mut zero, mut drop): (Text, Text, Option<Text>) = (result.clone(), result.clone(), None);
    if literals(clean, &part, &result) {
        let r = st(&result);
        let assigned = re(&format!(r"(?<![\w.>&]){r}\s*=\s*(-?{NUMBER})\s*;"));
        let mut hits: Vec<Text> = vec![];
        for (head, _) in &found.levels {
            for m in finditer(&assigned, clean, head.0, head.1) {
                hits.push(group(clean, &m, 1).to_vec());
            }
        }
        let before: Vec<Text> = finditer(&assigned, clean, found.outer.0, found.if_at).iter().map(|m| group(clean, m, 1).to_vec()).collect();
        let mut distinct = hits.clone();
        distinct.sort();
        distinct.dedup();
        if !hits.is_empty() && !before.is_empty() && distinct.len() == 1 {
            value = hits.last().unwrap().clone();
            zero = before.last().unwrap().clone();
            drop = Some(result.clone());
        }
    }
    let strip_drop = |block: &[char]| -> Text {
        let Some(d) = &drop else { return block.to_vec() };
        let d = st(d);
        let mut with_nl = block.to_vec();
        with_nl.push('\n');
        let a = sub(&re_m(&format!(r"^[ \t]*{d}\s*=\s*-?{NUMBER}\s*;[ \t]*\n?")), &with_nl, &[]);
        let b = sub(&re(&format!(r"(?<![\w.>&]){d}\s*=\s*-?{NUMBER}\s*;[ \t]*")), &a, &[]);
        rstrip(&b).to_vec()
    };
    let tests: Vec<Text> = nest.iter().map(|n| negate(&n.1)).collect();
    let again = negate(slice(source, found.exit.0, found.exit.1));
    let mut shapes: Vec<Vec<(Text, Text)>> = vec![];
    if tests.len() > 1 && !heads[1..].iter().any(|h| !strip(&strip_drop(h)).is_empty()) {
        let simple = cs(&format!(r"(?:{IDENT}\(.*\)|\(.*\))\s*[!=]=\s*\w+|{IDENT}"));
        let joined: Vec<String> = tests
            .iter()
            .map(|t| if fullmatch(&[&simple], 0, t).is_some() { st(t) } else { format!("({})", st(t)) })
            .collect();
        shapes.push(vec![(heads[0].clone(), cs(&joined.join(" || ")))]);
    }
    shapes.push(heads.iter().cloned().zip(tests.iter().cloned()).collect());
    let mut results: Vec<(String, Text)> = vec![];
    for shape in shapes {
        let mut inner: Vec<String> = vec![];
        for (head, test) in &shape {
            let h = strip_drop(head);
            if !strip(&h).is_empty() {
                inner.push(st(&h));
            }
            inner.push(format!("if ({}) {{\nreturn {};\n}}", st(test), st(&value)));
        }
        inner.push(st(&strip_drop(&text(found.step))));
        let lead = strip_drop(&text((found.then.0, found.loop_start)));
        let mut pieces: Vec<String> = vec![
            st(&strip_drop(&text((found.outer.0, found.if_at)))),
            format!("if ({}) {{", st(&text(found.condition))),
            st(&strip_drop(&text((found.block.0, found.guard_at)))),
            format!("if ({}) {{", st(&text(found.guard))),
            st(&lead),
            "do {".to_string(),
        ];
        pieces.extend(inner);
        pieces.push(format!("}} while ({});", st(&again)));
        pieces.push("}".to_string());
        pieces.push(st(&strip_drop(&text(found.skip))));
        pieces.push("continue;".to_string());
        pieces.push("}".to_string());
        pieces.push("break;".to_string());
        let before_hit = slice(source, 0, hit_start);
        let pad = before_hit.len() - before_hit.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let joined: Vec<&String> = pieces.iter().filter(|p| !strip(&cs(p)).is_empty()).collect();
        let joined_text = cs(&joined.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
        let body = indent(&joined_text, (pad / 4) as i64 + 1);
        let mut edits: Vec<Edit> = vec![
            (found.outer.0, found.outer.1, cs(&format!("\n{}\n{}", st(&body), " ".repeat(pad)))),
            (found.done, found.tail - 1, cs(&format!("\n    return {};\n", st(&zero)))),
        ];
        if let Some(d) = &drop {
            let d = st(d);
            let decl = re_m(&format!(r"^[ \t]*(?:unsigned\s+|signed\s+|register\s+)?(?!return\b){IDENT}\s+\**{d}\s*;[ \t]*\n"));
            if let Some(m) = search_in(&decl, clean, part.opening, hit_start) {
                edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
            }
            let set = re_m(&format!(r"^[ \t]*{d}\s*=\s*-?{NUMBER}\s*;[ \t]*\n"));
            for m in set.find_all(slice(clean, 0, hit_start)) {
                if m[0].unwrap() > part.opening {
                    edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
                }
            }
        }
        let child = edit(source, &edits);
        if child != source && !results.iter().any(|(_, c)| *c == child) {
            results.push((FAMILY.to_string(), child));
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_exit_loop_ladder.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
