//! local_web_split.py: a function-level scratch local that many arms assign afresh, split into one local per assignment web.
//! Complete for every argument (no keep-Python domain).
use super::case_temporary_repairs::{mentions, switches};
use super::csource::{blank, find};
use super::escape;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::strip;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "local_web_split";
const LIMIT: usize = 40;
const LISTED_LIMIT: usize = 16; // a listing's registers

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s(&escape(x))
}

struct Union {
    parent: Vec<usize>,
}

impl Union {
    fn find(&mut self, mut k: usize) -> usize {
        while self.parent[k] != k {
            self.parent[k] = self.parent[self.parent[k]];
            k = self.parent[k];
        }
        k
    }
    fn join(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        self.parent[ra] = rb;
    }
}

/// `_blocks(clean, opening, end)`, sorted.
pub fn blocks_of(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut out) = (vec![], vec![]);
    for (k, &c) in clean[opening.min(clean.len())..end.min(clean.len())].iter().enumerate() {
        let at = opening + k;
        if c == '{' {
            stack.push(at);
        } else if c == '}' {
            if let Some(o) = stack.pop() {
                out.push((o, at));
            }
        }
    }
    out.sort();
    out
}

/// `_depths(clean, opening, end)`: parenthesis depth in front of each position.
fn depths(clean: &[char], opening: usize, end: usize) -> Vec<i64> {
    let mut table = vec![0i64; end.saturating_sub(opening)];
    let mut depth = 0;
    for k in opening..end.min(clean.len()) {
        table[k - opening] = depth;
        match clean[k] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
    }
    table
}

fn innermost(blocks: &[(usize, usize)], pos: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &(a, b) in blocks {
        if a < pos && pos < b && best.map_or(true, |x| a > x.0) {
            best = Some((a, b));
        }
    }
    best
}

pub fn is_loop(clean: &[char], block: (usize, usize)) -> bool {
    let before = rstrip(&clean[..block.0]);
    if re(r"\bdo$").search(before, 0).is_some() {
        return true;
    }
    if before.last() != Some(&')') {
        return false;
    }
    let (mut depth, mut k) = (0i64, before.len() as isize - 1);
    while k >= 0 {
        let c = before[k as usize];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        k -= 1;
    }
    let head: &[char] = if k < 0 { &before[..before.len() - 1] } else { &before[..k as usize] };
    re(r"\b(?:for|while)\s*$").search(head, 0).is_some()
}

struct Assign {
    at: usize,
    lhs_end: usize,
    stmt_end: usize,
    block: (usize, usize),
    scope_end: usize,
}

/// A web: (members, edits, ok, first).
pub type Web = (Vec<usize>, Vec<(usize, usize)>, bool, usize);

fn label_re() -> crate::pyre::Regex {
    re_m(r"^[ \t]*(?:case\b[^:;{}\n]*|default)[ \t]*:(?!:)")
}

fn goto_label_re() -> crate::pyre::Regex {
    re_m(r"^[ \t]*(?!(?:case|default)\b)([A-Za-z_]\w*)[ \t]*:(?!:)")
}

fn owns_forward_labels(
    clean: &[char], start: usize, scope_end: usize, opening: usize, end: usize,
) -> bool {
    let body = slice(clean, start, scope_end);
    let labels = goto_label_re().find_all(body);
    if labels.is_empty() {
        return true;
    }
    let whole = slice(clean, opening, end);
    if re(r"\bgoto\s*\*").search(whole, 0).is_some() {
        return false;
    }
    labels.iter().all(|hit| {
        let name = esc(group(body, hit, 1));
        let refs = re(&format!(r"\bgoto\s+{name}\s*;")).find_all(clean);
        let at = start + hit[0].unwrap();
        !refs.is_empty()
            && refs.iter().all(|m| start <= m[0].unwrap() && m[1].unwrap() <= at)
            && re(&format!(r"&&\s*{name}\b")).search(clean, 0).is_none()
    })
}

fn leaves_forward(clean: &[char], body: &[char], var: &[char], scope_end: usize, end: usize) -> bool {
    let names: Vec<Text> = re(r"\bgoto\s+([A-Za-z_]\w*)\s*;").find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    if names.len() != re(r"\bgoto\b").find_all(body).len() {
        return false;
    }
    let uniq: BTreeSet<&Text> = names.iter().collect();
    let region = slice(clean, scope_end, end);
    for label in uniq {
        let pat = re_m(&format!(r"^[ \t]*{}[ \t]*:(?!:)", esc(label)));
        if pat.search(body, 0).is_some() {
            continue;
        }
        let Some(where_) = pat.search(region, 0) else { return false };
        let from = scope_end + where_[0].unwrap();
        let hay = &clean[..end.min(clean.len())];
        if from <= hay.len() && mentions(var).search_from(hay, from, false).is_some() {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn analyse(
    clean: &[char], var: &[char], decl: (usize, usize), opening: usize, end: usize, blocks: &[(usize, usize)], parens: &[i64], switches_: &[(usize, usize)],
    labels: &[usize], chained: bool, allow_closed_labels: bool,
) -> Option<Vec<Web>> {
    let pattern = mentions(var);
    if re(&format!(r"(?&)\s*{}\b(?!\s*(?:->|\[))", esc(var))).search(slice(clean, opening, end), 0).is_some() {
        return None;
    }
    let hay = &clean[..end.min(clean.len())];
    let mentions_: Vec<Caps> = finditer(&pattern, hay, opening + 1, end).into_iter().filter(|m| !(decl.0 <= m[0].unwrap() && m[0].unwrap() < decl.1)).collect();
    let mut assigns: Vec<Assign> = vec![];
    let mut reads: Vec<usize> = vec![];
    let eq = re(r"\s*=(?!=)");
    let case_tail = re(r"(?:\bcase\b[^:;{}]*|\bdefault|(?:^|[;{}\n])\s*[A-Za-z_]\w*)$");
    for m in &mentions_ {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let mut j = ms;
        while j > opening && py_isspace(clean[j - 1]) {
            j -= 1;
        }
        let before = &clean[opening.max(j.saturating_sub(60))..j];
        let after = slice(clean, me, me + 80);
        let depth = if ms >= opening && ms - opening < parens.len() { parens[ms - opening] } else { 0 };
        let plain = eq.match_at(after, 0).is_some()
            && depth == 0
            && (matches!(before.last(), Some(';') | Some('{') | Some('}'))
                || (before.last() == Some(&':') && case_tail.search(&before[..before.len() - 1], 0).is_some()));
        if !plain {
            reads.push(ms);
            continue;
        }
        let (mut stop, mut d) = (me, 0i64);
        let mut found = false;
        while stop < end {
            let ch = clean[stop];
            if ch == '(' {
                d += 1;
            } else if ch == ')' {
                d -= 1;
            } else if ch == ';' && d == 0 {
                found = true;
                break;
            }
            stop += 1;
        }
        if !found {
            return None;
        }
        assigns.push(Assign { at: ms, lhs_end: me, stmt_end: stop + 1, block: innermost(blocks, ms).unwrap_or((usize::MAX, usize::MAX)), scope_end: 0 });
    }
    if assigns.len() < 2 || assigns.iter().any(|a| a.block.0 == usize::MAX) {
        return None;
    }
    for i in 0..assigns.len() {
        let mut scope = assigns[i].block.1;
        for j in 0..assigns.len() {
            if j != i && assigns[j].block == assigns[i].block && assigns[j].at > assigns[i].at {
                scope = scope.min(assigns[j].stmt_end);
            }
        }
        for &q in labels {
            if assigns[i].stmt_end < q && q < scope && innermost(blocks, q) == Some(assigns[i].block) {
                scope = q;
            }
        }
        assigns[i].scope_end = scope;
    }
    let mut owner: Vec<(usize, usize)> = vec![];
    for &r in &reads {
        let mine: Vec<usize> = (0..assigns.len()).filter(|&k| assigns[k].stmt_end <= r && r < assigns[k].scope_end).collect();
        if mine.is_empty() {
            return None;
        }
        let best = mine.iter().copied().fold(mine[0], |b, k| if assigns[k].at > assigns[b].at { k } else { b });
        owner.push((r, best));
    }
    let mut web = Union { parent: (0..assigns.len()).collect() };
    if chained {
        for k in 0..assigns.len() {
            for &(r, source_web) in &owner {
                if assigns[k].lhs_end <= r && r < assigns[k].stmt_end {
                    web.join(k, source_web);
                }
            }
        }
    }
    for i in 0..assigns.len() {
        for j in 0..assigns.len() {
            let (outer, inner) = (&assigns[i], &assigns[j]);
            if i == j || !(outer.stmt_end <= inner.at && inner.at < outer.scope_end) || inner.block == outer.block {
                continue;
            }
            let (a, b) = inner.block;
            let leaves = re(r"\breturn\b[^;{}]*;\s*$").search(slice(clean, a + 1, b), 0).is_some();
            let seen = owner.iter().any(|&(r, k)| k == i && r > b && !leaves);
            if seen {
                web.join(i, j);
                continue;
            }
            let chain: Vec<(usize, usize)> = blocks.iter().copied().filter(|blk| blk.0 >= outer.stmt_end && blk.0 <= a && b <= blk.1).collect();
            let loops: Vec<(usize, usize)> = chain.into_iter().filter(|&blk| is_loop(clean, blk)).collect();
            // The outer value reaches the loop's top but is dead there when the loop body's first mention is a plain
            // assignment of its own (one that does not read the variable): no later read can see it.
            let dead_at_top = |top: (usize, usize)| {
                let first = mentions_.iter().map(|m| m[0].unwrap()).find(|&p| top.0 < p);
                // a `for` or `while` header runs before the body and again after it
                let mut at = top.0;
                while at > 0 && !matches!(clean[at - 1], '{' | '}') {
                    at -= 1;
                }
                let before: String = clean[at..top.0].iter().collect();
                let keyword = before.rfind("for").max(before.rfind("while")).map(|k| at + before[..k].chars().count());
                if keyword.is_some_and(|k| mentions_.iter().any(|m| k <= m[0].unwrap() && m[0].unwrap() < top.0)) {
                    return false;
                }
                // nothing in the loop reads the outer value: each read there has an assignment of the loop's own before it,
                // in its own block or one around it, however deep the first assignment stands
                !owner.iter().any(|&(r, k)| k == i && top.0 < r && r < top.1)
                    || (inner.block == top && first == Some(inner.at))
                    || assigns.iter().any(|a| Some(a.at) == first && a.block == top && !mentions_.iter().any(|m| a.lhs_end <= m[0].unwrap() && m[0].unwrap() < a.stmt_end))
            };
            if !loops.is_empty() && !dead_at_top(loops[0]) {
                web.join(i, j);
            }
        }
    }
    let mut groups: Vec<(usize, Vec<usize>)> = vec![];
    for k in 0..assigns.len() {
        let root = web.find(k);
        match groups.iter_mut().find(|g| g.0 == root) {
            Some(g) => g.1.push(k),
            None => groups.push((root, vec![k])),
        }
    }
    let label = label_re();
    let goto_label = goto_label_re();
    let mut result: Vec<Web> = vec![];
    for (_, members) in groups {
        let mut ok = true;
        for &k in &members {
            let a = &assigns[k];
            let body = slice(clean, a.stmt_end, a.scope_end);
            let safe_labels = if allow_closed_labels {
                owns_forward_labels(clean, a.stmt_end, a.scope_end, opening, end)
            } else {
                goto_label.search(body, 0).is_none()
            };
            if !safe_labels || !leaves_forward(clean, body, var, a.scope_end, end) {
                ok = false;
            }
            for q in finditer(&label, clean, a.stmt_end, a.scope_end) {
                let q = q[0].unwrap();
                if !switches_.iter().any(|&(b0, b1)| b0 > a.stmt_end && q < b1 && b1 <= a.scope_end) {
                    ok = false;
                }
            }
        }
        let mut edits: Vec<(usize, usize)> = members.iter().map(|&k| (assigns[k].at, assigns[k].lhs_end)).collect();
        for &(r, k) in &owner {
            if members.contains(&k) {
                edits.push((r, r + var.len()));
            }
        }
        let mut sorted = members.clone();
        sorted.sort_by_key(|&k| assigns[k].at);
        let first = members.iter().map(|&k| assigns[k].at).min().unwrap();
        result.push((sorted, edits, ok, first));
    }
    result.sort_by_key(|w| w.3);
    Some(result)
}

pub struct Plan {
    pub decl: Caps,
    pub var: Text,
    pub webs: Vec<Web>,
}

fn declaration_re() -> crate::pyre::Regex {
    re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n")
}

pub fn plans_of(source: &[char], name: &[char], chained: bool) -> (Text, Vec<Plan>) {
    plans(source, name, chained, false)
}

/// Also allow forward branches between the assignment and its uses when every
/// jump to each label originates after that same assignment.
pub fn plans_with_forward_labels(source: &[char], name: &[char]) -> (Text, Vec<Plan>) {
    plans(source, name, false, true)
}

fn plans(source: &[char], name: &[char], chained: bool, allow_closed_labels: bool) -> (Text, Vec<Plan>) {
    let Some(sp) = find(source, name) else { return (source.to_vec(), vec![]) };
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return (clean, vec![]) };
    let blocks = blocks_of(&clean, opening, end);
    let parens = depths(&clean, opening, end);
    let switches_ = switches(&clean, opening, end);
    let labels: Vec<usize> = finditer(&label_re(), &clean, opening, end).iter().map(|m| m[0].unwrap()).collect();
    let mut declarations: Vec<(Text, Caps)> = vec![];
    let mut names: Vec<(Text, usize)> = vec![];
    for m in finditer(&declaration_re(), &clean, opening + 1, end) {
        let text = slice(&clean, m[0].unwrap(), m[1].unwrap());
        let before = slice(&clean, opening + 1, m[0].unwrap());
        let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        let ty = group(&clean, &m, 2);
        if depth != 0 || ty.contains(&'(') || text.contains(&'[') || text.windows(8).any(|w| w == t("volatile").as_slice()) || text.contains(&'=') {
            continue;
        }
        let n = group(&clean, &m, 3).to_vec();
        match names.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 += 1,
            None => names.push((n.clone(), 1)),
        }
        if !declarations.iter().any(|(k, _)| *k == n) {
            declarations.push((n, m));
        }
    }
    let mut plans = vec![];
    for (var, decl) in declarations {
        if names.iter().find(|(k, _)| *k == var).unwrap().1 != 1 {
            continue;
        }
        let shadow = re_m(&format!(r"^[ \t]*(?!return\b|goto\b|else\b|case\b)[A-Za-z_][\w \t*]*[ \t*]{}[ \t]*[;=]", esc(&var)));
        if shadow.find_all(slice(&clean, opening, end)).len() != 1 {
            continue;
        }
        let dspan = (decl[0].unwrap(), decl[1].unwrap());
        let Some(mut webs) = analyse(&clean, &var, dspan, opening, end, &blocks, &parens, &switches_, &labels, false, allow_closed_labels) else { continue };
        if webs.is_empty() {
            continue;
        }
        let mut renamed = webs.iter().filter(|w| w.2).count();
        if chained {
            let v = esc(&var);
            let pat = format!(r"(?<![\w.>]){v}\s*=(?!=)[^;{{}}]*(?<![\w.>]){v}\b");
            if re(&pat).search(slice(&clean, opening, end), 0).is_none() {
                continue;
            }
            let split = webs.len();
            webs = analyse(&clean, &var, dspan, opening, end, &blocks, &parens, &switches_, &labels, true, allow_closed_labels).unwrap_or_default();
            renamed = webs.iter().filter(|w| w.2).count();
            if webs.len() >= split {
                continue;
            }
        }
        if renamed + usize::from(renamed < webs.len()) < 2 {
            continue;
        }
        plans.push(Plan { decl, var, webs });
    }
    (clean, plans)
}

pub fn identifiers(source: &[char]) -> BTreeSet<Text> {
    re(r"[A-Za-z_]\w*").find_all(source).iter().map(|m| group(source, m, 0).to_vec()).collect()
}

fn rindex(line: &[char], var: &[char]) -> usize {
    (0..=line.len() - var.len()).rev().find(|&i| line[i..].starts_with(var)).unwrap()
}

pub fn apply(source: &[char], plans: &[&Plan], drop_register: bool, taken: &mut BTreeSet<Text>) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut declarations: Vec<(usize, usize, Text)> = vec![];
    for plan in plans {
        let (ds, de) = (plan.decl[0].unwrap(), plan.decl[1].unwrap());
        let line = &source[ds..de];
        let cut = rindex(line, &plan.var);
        let mut names: Vec<Text> = vec![];
        let mut kept = false;
        let mut count = 0;
        for (_, spans, ok, _) in &plan.webs {
            if !ok {
                kept = true;
                continue;
            }
            count += 1;
            let mut name = t(&format!("{}_{count}", s(&plan.var)));
            while taken.contains(&name) {
                name.push('_');
            }
            taken.insert(name.clone());
            names.push(name.clone());
            for &(a, b) in spans {
                edits.push((a, b, name.clone()));
            }
        }
        let mut text: Text = vec![];
        for n in &names {
            text.extend_from_slice(&line[..cut]);
            text.extend_from_slice(n);
            text.extend_from_slice(&line[cut + plan.var.len()..]);
        }
        if drop_register {
            text = super::csource::sub(&re(r"\bregister\s+"), &text, &[]);
        }
        let mut full = if kept { line.to_vec() } else { vec![] };
        full.extend(text);
        declarations.push((ds, de, full));
    }
    let mut pieces = edits;
    pieces.extend(declarations);
    pieces.sort();
    pieces.reverse();
    let mut out = source.to_vec();
    for (a, b, new) in pieces {
        let mut next = out[..a.min(out.len())].to_vec();
        next.extend(new);
        next.extend_from_slice(&out[b.min(out.len())..]);
        out = next;
    }
    out
}

/// A scratch pointer declared in an inner block, hoisted to the function's declarations with the locals nothing reads
/// dropped (a pad array whose room the split's homes take, and names a declaration list leaves unmentioned), so the
/// split can take it. Each of these is worse alone, so they only go with the split. `None`: no inner pointer.
fn hoisted_scratch(source: &[char], name: &[char]) -> Option<Text> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0)?;
    let end = close(&clean, opening, '{', '}')?;
    let pointer = re_m(r"^[ \t]*((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_]\w*[ \t]*\*+[ \t]*([A-Za-z_]\w*))[ \t]*;[ \t]*\n");
    let mentions_of = |name: &[char]| re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(slice(&clean, opening, end)).len();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut moved: Text = vec![];
    for m in finditer(&pointer, &clean, opening + 1, end) {
        let (start, stop) = (m[0].unwrap(), m[1].unwrap());
        let before = &clean[opening + 1..start];
        let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        let local = group(&clean, &m, 2);
        let declarations = re_m(&format!(r"^[ \t]*(?!(?:return|goto|else|case)\b)[A-Za-z_][\w \t]*[ \t*]{}[ \t]*[;=,\[]", esc(local)));
        if depth < 1 || declarations.find_all(slice(&clean, opening, end)).len() != 1 {
            continue;
        }
        moved.extend(t(&format!("    {};\n", s(group(source, &m, 1)))));
        edits.push((start, stop, vec![]));
    }
    if edits.is_empty() {
        return None;
    }
    // the function's own declarations: drop arrays nothing else mentions and scalars nothing mentions
    let mut top = super::entry_parameter_copy_repairs::after_declarations(&clean, opening + 1, end);
    // past the last declaration's newline, so its whole line is among the declarations
    if clean.get(top) == Some(&'\n') {
        top += 1;
    }
    let array = re_m(r"^[ \t]*[A-Za-z_]\w*[ \t]+([A-Za-z_]\w*)[ \t]*\[[^\]\n]*\][ \t]*;[ \t]*\n");
    for m in finditer(&array, &clean, opening + 1, top) {
        if mentions_of(group(&clean, &m, 1)) == 1 {
            edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
        }
    }
    let list = re_m(r"^([ \t]*(?:s8|u8|s16|u16|s32|u32|f32|int)[ \t]+)([A-Za-z_]\w*(?:[ \t]*,[ \t]*[A-Za-z_]\w*)*)[ \t]*;[ \t]*\n");
    for m in finditer(&list, &clean, opening + 1, top) {
        let names: Vec<Text> = group(&clean, &m, 2).split(|&c| c == ',').map(|n| strip(n).to_vec()).collect();
        let kept: Vec<String> = names.iter().filter(|n| mentions_of(n) > 1).map(|n| s(n)).collect();
        if kept.len() < names.len() {
            let line = if kept.is_empty() { vec![] } else { t(&format!("{}{};\n", s(group(source, &m, 1)), kept.join(", "))) };
            edits.push((m[0].unwrap(), m[1].unwrap(), line));
        }
    }
    edits.push((top, top, moved));
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out: Text = vec![];
    let mut at = 0;
    for (start, stop, new) in edits {
        out.extend_from_slice(&source[at..start]);
        out.extend(new);
        at = stop;
    }
    out.extend_from_slice(&source[at..]);
    Some(out)
}

/// The function's first scalar declaration lists (`u32 v0, v1, v2;`) with the names of `out` taken out of them, each
/// declared on a line of its own behind its list, or with every name when `out` is `None`. Only names that are plain
/// scalars all through the list: a list with a star, an array or an initialiser stays as it is.
fn listed_on_own_lines(source: &[char], name: &[char], out: Option<&[char]>) -> Option<Text> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0)?;
    let end = close(&clean, opening, '{', '}')?;
    // with the last declaration's newline, which the pattern asks for
    let top = (super::entry_parameter_copy_repairs::after_declarations(&clean, opening + 1, end) + 1).min(end);
    let list = re_m(r"^([ \t]*(?!(?:return|goto|else|case|static|extern|volatile)\b)[A-Za-z_][A-Za-z_0-9 \t]*?[ \t]+)([A-Za-z_]\w*(?:[ \t]*,[ \t]*[A-Za-z_]\w*)+)[ \t]*;[ \t]*(?=\n)");
    let mut text = source.to_vec();
    let mut changed = false;
    for m in finditer(&list, &clean, opening + 1, top).into_iter().rev() {
        let names: Vec<Text> = group(&clean, &m, 2).split(|&c| c == ',').map(|n| strip(n).to_vec()).collect();
        let own: Vec<&Text> = names.iter().filter(|n| out.map_or(true, |o| o == n.as_slice())).collect();
        if own.is_empty() {
            continue;
        }
        let kind = s(group(&clean, &m, 1));
        let rest: Vec<String> = names.iter().filter(|n| !own.contains(n)).map(|n| s(n)).collect();
        let mut lines: Vec<String> = if rest.is_empty() { vec![] } else { vec![format!("{kind}{};", rest.join(", "))] };
        lines.extend(own.iter().map(|n| format!("{kind}{};", s(n))));
        text.splice(m[0].unwrap()..m[1].unwrap(), t(&lines.join("\n")));
        changed = true;
    }
    changed.then_some(text)
}

/// The splits of locals declared in a list, one local at a time: the declaration line this module edits is a single
/// one, so such a local is taken out of its list first. It is how the function written from its Thumb listing declares
/// its registers (`u32 v0, v1, v2;`, `thumb_register_transcription`): each register is one variable for all the values
/// it ever held there, and GCC then ranks the values' lives together (a store's address and, later, a loop's byte).
/// Case: a 60-instruction GBA block walker (gcc-3.0-gba -Os), 115 -> 5 with the one register split.
fn listed(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(every) = listed_on_own_lines(source, name, None) else { return vec![] };
    let known: Vec<Text> = plans_of(source, name, false).1.into_iter().map(|p| p.var).collect();
    let vars: Vec<Text> = plans_of(&every, name, false).1.into_iter().map(|p| p.var).filter(|v| !known.contains(v)).collect();
    vars.iter()
        .take(LISTED_LIMIT)
        .filter_map(|var| {
            let alone = listed_on_own_lines(source, name, Some(var))?;
            let plans = plans_of(&alone, name, false).1;
            let plan = plans.iter().find(|p| p.var == *var)?;
            Some(apply(&alone, &[plan], false, &mut identifiers(&alone)))
        })
        .collect()
}

/// `variants(source, name)`: [`splits`], and those of the locals a declaration list names.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result = splits(source, name);
    for text in listed(source, name) {
        if result.len() < LIMIT && !result.iter().any(|(_, x)| *x == text) {
            result.push((FAMILY.to_string(), text));
        }
    }
    result
}

/// The splits of locals with a declaration line of their own: what the repairs that build on a split start from.
pub fn splits(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let (_clean, plans) = plans_of(source, name, false);
    let chains = plans_of(source, name, true).1;
    let mut result: Vec<(String, Text)> = vec![];
    let mut emit = |text: Text, result: &mut Vec<(String, Text)>| {
        if text != source && !result.iter().any(|(_, x)| *x == text) && result.len() < LIMIT {
            result.push((FAMILY.to_string(), text));
        }
    };
    for plan in chains.iter().chain(plans.iter()) {
        let text = apply(source, &[plan], false, &mut identifiers(source));
        emit(text, &mut result);
    }
    if !plans.is_empty() {
        let all: Vec<&Plan> = plans.iter().collect();
        let a = apply(source, &all, false, &mut identifiers(source));
        emit(a, &mut result);
        let b = apply(source, &all, true, &mut identifiers(source));
        emit(b, &mut result);
    }
    if let Some(lifted) = hoisted_scratch(source, name) {
        let plans = plans_of(&lifted, name, false).1;
        if !plans.is_empty() {
            let all: Vec<&Plan> = plans.iter().collect();
            emit(apply(&lifted, &all, false, &mut identifiers(&lifted)), &mut result);
        }
    }
    let _ = span as fn(&[Option<usize>], usize) -> (usize, usize);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "local_web_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[fs(&t(f)), fs(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod loop_top_kill_tests {
    use super::*;

    #[test]
    fn a_web_killed_at_the_loop_top_is_not_joined_to_the_loop_web() {
        let src = "void f(s32 *p, s32 *q) {\n    s32 v;\n    s32 i;\n    do {\n        v = *p;\n        if (v != 0) {\n            for (i = 0; i < 2; i++) {\n                v = *q;\n                use(tbl[v], v);\n                v = 0;\n                if (find(i)) {\n                    v = 1;\n                }\n                if (v == 0) {\n                    continue;\n                }\n                hit();\n            }\n        }\n        p++;\n    } while (p < q);\n}\n";
        let got = variants(&src.chars().collect::<Vec<_>>(), &['f']);
        assert!(got.iter().any(|(_, t)| { let t: String = t.iter().collect(); t.contains("v_1 = *p;") && t.contains("v_2 = *q;") && t.contains("v_3 = 0;") }), "{:?}", got.iter().map(|(_, t)| t.iter().collect::<String>()).collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod hoisted_scratch_tests {
    use super::*;

    #[test]
    fn hoists_splits_and_drops_the_pad_in_one_child() {
        let src = "void f(s32 **arg0, s32 a) {\n    s32 w0, n, h;\n    s32 tmp[50];\n\n    w0 = a;\n    if (w0) {\n        s32 *p;\n        h = 1;\n        p = *arg0;\n        *arg0 += 2;\n        p[0] = w0;\n        p = *arg0;\n        *arg0 += 2;\n        p[0] = h;\n    }\n}\n";
        let got: Vec<String> = variants(&src.chars().collect::<Vec<_>>(), &['f']).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(got.iter().any(|c| c.contains("s32 *p_1;\n    s32 *p_2;\n") && c.contains("s32 w0, h;") && !c.contains("tmp[50]")), "{got:#?}");
    }
}

#[cfg(test)]
mod declaration_list_tests {
    use super::*;

    const SOURCE: &str = "void f(s32 *a, s32 *b) {\n    u32 v0, v1, v2, *w;\n    u32 v3, v4, v5;\n\n    v3 = (u32)b;\n    if ((u16)v3 & 0x20000) v3 = 0;\n    v4 = g(1);\n    *(u32 *)v3 = v4;\n    while (1) {\n        v3 = *(u8 *)v4;\n        v4 += 1;\n        if (v3 == 0) {\n            break;\n        }\n        v4 += v3 * 6;\n    }\n    *a = v4;\n}\n";

    #[test]
    fn a_register_of_a_declaration_list_is_split_alone() {
        let got: Vec<String> = variants(&t(SOURCE), &['f']).iter().map(|(_, c)| c.iter().collect()).collect();
        assert_eq!(got.len(), 1, "{got:#?}");
        let c = &got[0];
        assert!(c.contains("    u32 v0, v1, v2, *w;\n    u32 v4, v5;\n    u32 v3_1;\n    u32 v3_2;\n\n"), "{c}");
        assert!(c.contains("v3_1 = (u32)b;\n    if ((u16)v3_1 & 0x20000) v3_1 = 0;") && c.contains("*(u32 *)v3_1 = v4;"), "{c}");
        assert!(c.contains("v3_2 = *(u8 *)v4;") && c.contains("v4 += v3_2 * 6;"), "{c}");
    }

    #[test]
    fn a_value_set_first_in_a_nested_loop_is_its_own() {
        let nested = SOURCE.replace("        v3 = *(u8 *)v4;\n        v4 += 1;\n", "        do {\n            v3 = *(u8 *)v4;\n            v4 += v3;\n        } while (v4 & 1);\n").replace("        if (v3 == 0) {", "        if (v4 == 0) {").replace("v4 += v3 * 6;", "v4 += 6;");
        let got: Vec<String> = variants(&t(&nested), &['f']).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(got.iter().any(|c| c.contains("*(u32 *)v3_1 = v4;") && c.contains("v3_2 = *(u8 *)v4;\n            v4 += v3_2;")), "{got:#?}");
        // read behind the nested loop, or at the outer loop's top, the value is the same variable
        for (old, new) in [("v4 += 6;", "v4 += v3;"), ("        do {", "        v4 += v3;\n        do {")] {
            let got = variants(&t(&nested.replace(old, new)), &['f']);
            assert!(got.iter().all(|(_, c)| !s(c).contains("v3_1")), "{:#?}", got.iter().map(|(_, c)| s(c)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn one_value_stays_one_variable() {
        // the byte is carried into the loop: one web
        let one = SOURCE.replace("        v3 = *(u8 *)v4;\n", "        v3 += *(u8 *)v4;\n");
        assert!(variants(&t(&one), &['f']).is_empty());
    }
}
