//! Rust-only repair: a walk along one row of a table by byte offset, until a zero element, written over the table's own
//! subscripts.
//!
//! ```text
//! temp = gPage;
//! if (*(s32 *)((u8 *)&T + temp * 0x18) != 0) {
//!     o = 0;
//!     do {                                                         for (o = 0; T[gPage][o] != 0; o++) {
//!         show(*(s32 *)(o + ((temp * 0x18) + (u8 *)&T)));     ->       show(T[gPage][o]);
//!         o += 4;                                                      y += step();
//!         y += step();                                             }
//!     } while (*(s32 *)(o + ((gPage * 0x18) + (u8 *)&T)) != 0);
//! }
//! ```
//!
//! Why (KMC GCC 2.7.2 `-O2`): the row's subscript is a global that every call in the loop may change, so the source reads it at
//! each use. m2c follows the registers instead: the loop's rotated guard, the offset loop.c made of the counter, and the
//! first value held in a temp. Written over the subscripts, loop.c makes the same offset itself and keeps the
//! table's address apart from the row's.
//!
//! Not a rule: the address is a sum in any order and nesting, read at an unbounded number of places in a loop body with calls
//! and blocks of its own, and the table's declaration has to follow.
//!
//! Offered for a loop whose condition reads a 4-byte element at `table + row * K + offset`, whose offset starts at 0, steps by 4
//! once and is read nowhere else; every address with the offset in the loop has to be of the same table and stride.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, group, re, rstrip, span, whole_group};
use super::rules::never_read_after;
use super::{escape, RustRepairMeta};

const FAMILY: &str = "table_row_sentinel_walk";
const IDENT: &str = r"[A-Za-z_]\w*";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 641,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn string(x: &[char]) -> String {
    x.iter().collect()
}

fn strip(x: &[char]) -> &[char] {
    let from = x.iter().position(|c| !c.is_whitespace()).unwrap_or(x.len());
    rstrip(&x[from..])
}

fn number(x: &str) -> Option<usize> {
    match x.strip_prefix("0x").or_else(|| x.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => x.parse().ok(),
    }
}

/// The terms of a sum, its brackets opened.
fn terms(x: &[char], out: &mut Vec<Text>) {
    let x = strip(x);
    if whole_group(x) {
        return terms(&x[1..x.len() - 1], out);
    }
    let (mut depth, mut from, mut parts) = (0i64, 0, vec![]);
    for (i, &c) in x.iter().enumerate() {
        depth += matches!(c, '(' | '[') as i64 - matches!(c, ')' | ']') as i64;
        if c == '+' && depth == 0 {
            parts.push(&x[from..i]);
            from = i + 1;
        }
    }
    if parts.is_empty() {
        out.push(x.to_vec());
        return;
    }
    parts.push(&x[from..]);
    for part in parts {
        terms(part, out);
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Access {
    at: (usize, usize),
    element: String,
    table: String,
    row: String,
    stride: usize,
    /// The offset local of the sum, if it has one.
    offset: Option<String>,
}

struct Function<'a> {
    clean: &'a [char],
    opening: usize,
    end: usize,
}

impl Function<'_> {
    /// What the last `name = VALUE;` before `at` gives a local, when it is one of the shapes `value` says.
    fn last_value(&self, name: &str, at: usize, value: &str) -> Option<String> {
        let text = &self.clean[self.opening..at];
        let sets = re(&format!(r"(?<![\w.>*]){}\s*=(?!=)\s*([^;]*);", string(&escape(&t(name))))).find_all(text);
        let set = strip(group(text, sets.last()?, 1)).to_vec();
        re(&format!(r"^(?:{value})\Z")).match_at(&set, 0).map(|m| string(group(&set, &m, 1)))
    }

    /// The element read at `at`, where a `*(T *)(` starts.
    fn access(&self, at: usize) -> Option<Access> {
        let head = re(&format!(r"\*\(\s*((?:struct )?{IDENT}(?: \*+)?)\s*\*\)\s*\(")).match_at(&self.clean[at..self.end], 0)?;
        let open = at + head[1]? - 1;
        let stop = close_paren(self.clean, open)?;
        let element = string(strip(group(&self.clean[at..self.end], &head, 1)));
        if !matches!(element.as_str(), "s32" | "u32" | "int" | "f32") && !element.ends_with('*') {
            return None;
        }
        let mut parts = vec![];
        terms(&self.clean[open + 1..stop - 1], &mut parts);
        let (mut table, mut row, mut offset) = (None, None, None);
        for part in parts {
            if let Some(m) = re(&format!(r"^({IDENT})\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\Z")).match_at(&part, 0) {
                let stride = number(&string(group(&part, &m, 2)))?;
                if row.replace((string(group(&part, &m, 1)), stride)).is_some() {
                    return None;
                }
            } else if let Some(m) = re(&format!(r"^(\(\s*{IDENT}\s*\*\)\s*)?(&?)\s*({IDENT})\Z")).match_at(&part, 0) {
                let name = string(group(&part, &m, 3));
                let plain = m[2].is_none() && group(&part, &m, 2).is_empty();
                let symbol = format!(r"(?:\(\s*{IDENT}\s*\*\)\s*)?&?\s*({IDENT})");
                if !plain || self.file_symbol(&name) {
                    if table.replace(name).is_some() {
                        return None;
                    }
                } else if let Some(name) = self.last_value(&name, at, &symbol).filter(|n| self.file_symbol(n)) {
                    if table.replace(name).is_some() {
                        return None;
                    }
                } else if offset.replace(name).is_some() {
                    return None;
                }
            } else {
                return None;
            }
        }
        let (row, stride) = row?;
        (stride >= 8 && stride % 4 == 0).then_some(())?;
        Some(Access { at: (at, stop), element, table: table?, row, stride, offset })
    }

    fn file_symbol(&self, name: &str) -> bool {
        self.declaration(name).is_some()
    }

    /// Where the file declares `name`: `extern ... name...;`.
    fn declaration(&self, name: &str) -> Option<(usize, usize)> {
        let hit = re(&format!(r"(?<![^\n])extern\b[^;(){{}}]*\b{}\b[^;(){{}}]*;", string(&escape(&t(name))))).search(self.clean, 0)?;
        Some((hit[0]?, hit[1]?))
    }

    /// The accesses in `from..to` whose sum has `offset`; `None` when the local is read there in any other way than `steps` times.
    fn walked(&self, from: usize, to: usize, offset: &str, steps: usize) -> Option<Vec<Access>> {
        let mut out: Vec<Access> = vec![];
        let mut at = from;
        while at < to {
            match (self.clean[at] == '*').then(|| self.access(at)).flatten() {
                Some(found) if found.at.1 <= to && found.offset.as_deref() == Some(offset) => {
                    at = found.at.1;
                    out.push(found);
                }
                _ => at += 1,
            }
        }
        let name = re(&format!(r"\b{}\b", string(&escape(&t(offset)))));
        let reads = |from: usize, to: usize| name.find_all(&self.clean[from..to]).len();
        let inside: usize = out.iter().map(|a| reads(a.at.0, a.at.1)).sum();
        let same = out.iter().all(|a| (&a.table, a.stride, &a.element) == (&out[0].table, out[0].stride, &out[0].element));
        (!out.is_empty() && same && reads(from, to) == inside + steps).then_some(out)
    }

    /// `row`, or the variable it was copied from.
    fn row(&self, row: &str, at: usize) -> String {
        if self.file_symbol(row) {
            return row.to_string();
        }
        self.last_value(row, at, &format!("({IDENT})")).unwrap_or_else(|| row.to_string())
    }
}

/// One loop: what it covers, where its body is, its step, its accesses and, when a guard goes, the local that held the first value.
struct Walk {
    span: (usize, usize),
    body: (usize, usize),
    step: (usize, usize),
    offset: String,
    accesses: Vec<Access>,
    condition: Access,
    guard: Option<Option<String>>,
}

fn walk(f: &Function, step: (usize, usize), offset: &str) -> Option<Walk> {
    let clean = f.clean;
    let (mut depth, mut open) = (0i64, step.0);
    loop {
        if open <= f.opening {
            return None;
        }
        open -= 1;
        match clean[open] {
            '}' => depth += 1,
            '{' if depth == 0 => break,
            '{' => depth -= 1,
            _ => {}
        }
    }
    let stop = close(clean, open, '{', '}')?;
    let starts = re(&format!(r"\b{}\s*=\s*0\s*;\s*\Z", string(&escape(&t(offset)))));
    // the whole condition reads one element
    let reads = |from: usize, to: usize| -> Option<Access> {
        let from = from + clean[from..to].iter().position(|c| !c.is_whitespace())?;
        let found = f.access(from)?;
        re(r"^\s*!=\s*(?:0|NULL)\s*\Z").match_at(&clean[found.at.1..to], 0).map(|_| found)
    };
    let before = rstrip(&clean[..open]);
    if before.ends_with(&['d', 'o']) {
        let tail = re(r"^\s*while\s*\(").match_at(&clean[stop..f.end], 0)?;
        let paren = stop + tail[1]? - 1;
        let after = close_paren(clean, paren)?;
        let condition = reads(paren + 1, after - 1)?;
        let close_guard = re(r"^\s*;\s*\}").match_at(&clean[after..f.end], 0)?;
        let end = after + close_guard[1]?;
        if re(r"^\s*else\b").match_at(&clean[end..f.end], 0).is_some() {
            return None;
        }
        let head = &clean[..before.len() - 2];
        let start = starts.search(&head[f.opening..], 0)?;
        let guard = rstrip(&clean[..f.opening + start[0]?]);
        if guard.last() != Some(&'{') {
            return None;
        }
        // `if (E != 0) {` or `v = E; if (v != 0) {`
        let text = rstrip(&guard[..guard.len() - 1]);
        let ifs = re(r"\bif\s*\(").find_all(&text[f.opening..]);
        let hit = ifs.iter().rev().find(|m| close_paren(text, f.opening + m[1].unwrap() - 1) == Some(text.len()))?;
        let (from, inner) = (f.opening + hit[0]?, f.opening + hit[1]?);
        let (from, first, held) = match reads(inner, text.len() - 1) {
            Some(first) => (from, first, None),
            None => {
                let cond = &clean[inner..text.len() - 1];
                let m = re(&format!(r"^\s*({IDENT})\s*!=\s*0\s*\Z")).match_at(cond, 0)?;
                let held = string(group(cond, &m, 1));
                let sets = re(&format!(r"(?<![\w.>*]){}\s*=\s*(?=\*)", string(&escape(&t(&held))))).find_all(&clean[f.opening..from]);
                let set = sets.last()?;
                let first = f.access(f.opening + set[1]?)?;
                if string(strip(&clean[first.at.1..from])) != ";" {
                    return None;
                }
                let name = re(&format!(r"\b{}\b", string(&escape(&t(&held)))));
                if name.search(&clean[open..end], 0).is_some() {
                    return None;
                }
                (f.opening + set[0]?, first, Some(held))
            }
        };
        if first.offset.is_some() || (&first.table, first.stride) != (&condition.table, condition.stride) {
            return None;
        }
        let accesses = f.walked(open, after, offset, 1)?;
        return Some(Walk { span: (from, end), body: (open, stop), step, offset: offset.to_string(), accesses, condition, guard: Some(held) });
    }
    let whiles = re(r"\bwhile\s*\(").find_all(&clean[f.opening..open]);
    let hit = whiles.iter().rev().find(|m| close_paren(clean, f.opening + m[1].unwrap() - 1) == Some(before.len()))?;
    let (from, inner) = (f.opening + hit[0]?, f.opening + hit[1]?);
    let condition = reads(inner, before.len() - 1)?;
    starts.search(&clean[f.opening..from], 0)?;
    let accesses = f.walked(from, stop, offset, 1)?;
    Some(Walk { span: (from, stop), body: (open, stop), step, offset: offset.to_string(), accesses, condition, guard: None })
}

/// `for (o = 0; E != 0; o += 4) {`: the header at `from`.
fn for_walk(f: &Function, from: usize) -> Option<Walk> {
    let clean = f.clean;
    let head = re(&format!(r"for\s*\(\s*({IDENT})\s*=\s*0\s*;")).match_at(&clean[from..f.end], 0)?;
    let offset = string(group(&clean[from..f.end], &head, 1));
    let paren = from + clean[from..].iter().position(|&c| c == '(')?;
    let after = close_paren(clean, paren)?;
    let inner = from + head[1]?;
    let step = re(&format!(r";\s*({}\s*\+=\s*4)\s*\)\Z", string(&escape(&t(&offset))))).search(&clean[inner..after], 0)?;
    let at = inner + clean[inner..after].iter().position(|c| !c.is_whitespace())?;
    let condition = f.access(at)?;
    re(r"^\s*!=\s*(?:0|NULL)\s*\Z").match_at(&clean[condition.at.1..inner + step[0]?], 0)?;
    let open = after + clean[after..f.end].iter().position(|c| !c.is_whitespace())?;
    if clean[open] != '{' {
        return None;
    }
    let stop = close(clean, open, '{', '}')?;
    let accesses = f.walked(inner, stop, &offset, 1)?;
    let step = (inner + step[2]?, inner + step[3]?);
    Some(Walk { span: (from, stop), body: (open, stop), step, offset, accesses, condition, guard: None })
}

/// Whether the function names `offset` only in `for (offset = 0; ...)` loops: each starts it again, in whatever arm it stands.
fn restarted(f: &Function, offset: &str) -> bool {
    let n = string(&escape(&t(offset)));
    let mut rest = f.clean[f.opening..f.end].to_vec();
    let head = re(&format!(r"\bfor\s*\(\s*{n}\s*=\s*0\s*;"));
    while let Some(m) = head.search(&rest, 0) {
        let from = m[0].unwrap();
        let paren = from + rest[from..].iter().position(|&c| c == '(').unwrap();
        let Some(after) = close_paren(&rest, paren) else { return false };
        let open = after + rest[after..].iter().take_while(|c| c.is_whitespace()).count();
        let Some(stop) = (rest.get(open) == Some(&'{')).then(|| close(&rest, open, '{', '}')).flatten() else { return false };
        rest.drain(from..stop);
    }
    let named = re(&format!(r"(?<![\w.>]){n}\b")).find_all(&rest);
    let [only] = &named[..] else { return false };
    re(r"\s*[;,]").match_at(&rest, only[1].unwrap()).is_some() && re(r"\w[ \t]+\Z|,\s*\Z").search(&rest[..only[0].unwrap()], 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let f = Function { clean: &part.clean, opening: part.opening, end: part.end };
    let body = &f.clean[f.opening..f.end];
    let mut walks: Vec<Walk> = vec![];
    let loops = re(&format!(r"(?<![\w.>])({IDENT})\s*\+=\s*4\s*;|\bfor\s*\(\s*{IDENT}\s*=\s*0\s*;"));
    for m in loops.find_all(body) {
        let at = (f.opening + m[0].unwrap(), f.opening + m[1].unwrap());
        let found = if m[2].is_some() { walk(&f, at, &string(group(body, &m, 1))) } else { for_walk(&f, at.0) };
        let Some(found) = found else { continue };
        if walks.last().is_none_or(|last| last.span.1 <= found.span.0)
            && (never_read_after(f.clean, f.opening, f.end, found.span.1, &t(&found.offset)) || restarted(&f, &found.offset))
            && found.guard.iter().flatten().all(|held| never_read_after(f.clean, f.opening, f.end, found.span.1, &t(held)))
        {
            walks.push(found);
        }
    }
    if walks.is_empty() {
        return vec![];
    }
    // each table: read by its subscripts when its declaration has them or can be given them, else through a cast
    let mut shared: Vec<Edit> = vec![];
    let mut spelled: Vec<(String, usize, String, String)> = vec![];
    for w in &walks {
        let (table, stride, element) = (&w.condition.table, w.condition.stride, &w.condition.element);
        if spelled.iter().any(|s| (&s.0, s.1) == (table, stride)) {
            continue;
        }
        let columns = stride / 4;
        let named = string(&escape(&t(table)));
        let Some(at) = f.declaration(table) else { return vec![] };
        let declared = &f.clean[at.0..at.1];
        let (mut head, mut cast) = (table.clone(), String::new());
        let rows = re(&format!(r"^extern\s+((?:struct )?{IDENT}\s*\**)\s*\b{named}\s*\[\w*\]\s*\[(\w+)\]\s*;")).match_at(declared, 0);
        let fits = rows.as_ref().is_some_and(|m| number(&string(group(declared, m, 2))) == Some(columns));
        if let Some(m) = rows.filter(|_| fits) {
            let own = string(strip(group(declared, &m, 1)));
            if own != *element {
                if !own.ends_with('*') && !matches!(own.as_str(), "s32" | "u32" | "int" | "f32") {
                    return vec![];
                }
                cast = format!("({element}) ");
            }
        } else {
            let mentions = re(&format!(r"\b{named}\b")).find_all(f.clean);
            let covered = |p: usize| {
                (at.0..at.1).contains(&p) || walks.iter().any(|w| w.accesses.iter().any(|a| (a.at.0..a.at.1).contains(&p)) || (w.guard.is_some() && (w.span.0..w.body.0).contains(&p)))
            };
            if mentions.iter().all(|m| covered(m[0].unwrap())) {
                shared.push((at.0, at.1, t(&format!("extern {element}{}{table}[][{columns}];", if element.ends_with('*') { "" } else { " " }))));
            } else {
                head = format!("(({element} (*)[{columns}]) &{table})");
            }
        }
        spelled.push((table.clone(), stride, head, cast));
    }
    let read = |a: &Access, counter: &str, bare: bool| {
        let (_, _, head, cast) = spelled.iter().find(|s| (&s.0, s.1) == (&a.table, a.stride)).unwrap();
        format!("{}{head}[{}][{counter}]", if bare { "" } else { cast }, f.row(&a.row, a.at.0))
    };
    // the counter: the offset's own local, a fresh one, or the local that held the first value
    let mut counters: Vec<&dyn Fn(&Walk) -> String> = vec![&|w| w.offset.clone()];
    if walks.iter().any(|w| w.guard.is_some()) {
        counters.push(&|w| if w.guard.is_some() { "__column".into() } else { w.offset.clone() });
    }
    if walks.iter().any(|w| matches!(w.guard, Some(Some(_)))) {
        counters.push(&|w| w.guard.clone().flatten().unwrap_or_else(|| w.offset.clone()));
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (n, counter) in counters.iter().enumerate() {
        let mut edits = shared.clone();
        if n == 1 {
            edits.push((f.opening + 1, f.opening + 1, t("\n    s32 __column;")));
        }
        for w in &walks {
            let c = counter(w);
            for a in w.accesses.iter().filter(|a| w.guard.is_none() || a.at.0 < w.body.1) {
                edits.push((a.at.0, a.at.1, t(&read(a, &c, w.guard.is_none() && a.at.0 < w.body.0))));
            }
            if w.guard.is_none() {
                let ends = if f.clean[w.step.1 - 1] == ';' { ";" } else { "" };
                edits.push((w.step.0, w.step.1, t(&format!("{c}++{ends}"))));
                continue;
            }
            edits.push((w.span.0, w.body.0, t(&format!("for ({c} = 0; {} != 0; {c}++) ", read(&w.condition, &c, true)))));
            edits.push((w.body.1, w.span.1, vec![]));
            // the step's own line goes with it
            let line = f.clean[..w.step.0].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
            let alone = strip(&f.clean[line..w.step.0]).is_empty() && f.clean.get(w.step.1) == Some(&'\n');
            edits.push(if alone { (line, w.step.1 + 1, vec![]) } else { (w.step.0, w.step.1, vec![]) });
        }
        // a copy of the row that nothing reads any more
        for w in walks.iter().filter(|w| w.guard.is_some()) {
            for a in w.accesses.iter().chain([&w.condition]) {
                drop_copy(&f, &walks, &a.row, &mut edits);
            }
            if let Some(first) = first_row(&f, w) {
                drop_copy(&f, &walks, &first, &mut edits);
            }
        }
        edits.sort_by_key(|e| (e.0, e.1));
        edits.dedup();
        if edits.windows(2).any(|e| e[0].1 > e[1].0) {
            return out;
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out
}

/// The row the guard's own read uses.
fn first_row(f: &Function, w: &Walk) -> Option<String> {
    (w.span.0..w.body.0).filter(|&at| f.clean[at] == '*').find_map(|at| f.access(at)).map(|a| a.row)
}

/// `row = G;` goes when the walks held every read of the local.
fn drop_copy(f: &Function, walks: &[Walk], row: &str, edits: &mut Vec<Edit>) {
    if f.file_symbol(row) {
        return;
    }
    let body = &f.clean[f.opening..f.end];
    let name = string(&escape(&t(row)));
    let sets = re(&format!(r"\n[ \t]*{name}\s*=\s*{IDENT}\s*;(?=\n)")).find_all(body);
    let [set] = &sets[..] else { return };
    let set = (f.opening + set[0].unwrap(), f.opening + set[1].unwrap());
    let declared = re(&format!(r"\n[ \t]*{IDENT}\s+{name}\s*;")).search(body, 0).map(|m| span(&m, 0));
    let covered = |p: usize| {
        (set.0..set.1).contains(&p)
            || declared.is_some_and(|d| (f.opening + d.0..f.opening + d.1).contains(&p))
            || walks.iter().any(|w| w.accesses.iter().any(|a| (a.at.0..a.at.1).contains(&p)) || (w.guard.is_some() && (w.span.0..w.body.0).contains(&p)))
    };
    let edit = (set.0, set.1, vec![]);
    if declared.is_some() && !edits.contains(&edit) && re(&format!(r"\b{name}\b")).find_all(body).iter().all(|m| covered(f.opening + m[0].unwrap())) {
        edits.push(edit);
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_row_sentinel_walk.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&t(f)), s(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&t(source), &t("menu")).into_iter().map(|(_, x)| string(&x)).collect()
    }

    const GUARDED: &str = "extern s32 gPage;\nextern char T[];\nvoid menu(s32 x) {\n    s32 temp;\n    s32 o;\n    s32 y;\n    y = 0;\n    temp = gPage;\n    if (*(s32 *)((u8 *)&T + temp * 0x18) != 0) {\n        o = 0;\n        do {\n            show(*(s32 *)(o + ((temp * 0x18) + (u8 *)&T)), y, *(s32 *)(T + o + (gPage * 0x18)));\n            o += 4;\n            y += step();\n        } while (*(s32 *)(o + ((gPage * 0x18) + (u8 *)&T)) != 0);\n    }\n    end(y);\n}\n";

    #[test]
    fn a_rotated_guard_and_its_byte_offset_become_a_for_loop() {
        let out = children(GUARDED);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0], "extern s32 gPage;\nextern s32 T[][6];\nvoid menu(s32 x) {\n    s32 temp;\n    s32 o;\n    s32 y;\n    y = 0;\n    for (o = 0; T[gPage][o] != 0; o++) {\n            show(T[gPage][o], y, T[gPage][o]);\n            y += step();\n        }\n    end(y);\n}\n");
        assert!(out[1].contains("{\n    s32 __column;") && out[1].contains("for (__column = 0; T[gPage][__column] != 0; __column++) {"), "{}", out[1]);
        // a table whose rows are declared keeps its declaration
        let rows = children(&GUARDED.replace("extern char T[];", "extern char *T[][6];"));
        assert!(rows[0].contains("extern char *T[][6];") && rows[0].contains("T[gPage][o] != 0;") && rows[0].contains("show((s32) T[gPage][o], y,"), "{}", rows[0]);
        // and one the function also reads some other way is cast at each use
        let other = children(&GUARDED.replace("end(y)", "end(&T)"));
        assert!(other[0].contains("extern char T[];") && other[0].contains("show(((s32 (*)[6]) &T)[gPage][o], y,"), "{}", other[0]);
    }

    #[test]
    fn a_guard_on_a_held_first_value_goes_with_it() {
        let held = GUARDED.replace("    if (*(s32 *)((u8 *)&T + temp * 0x18) != 0) {", "    v = *(s32 *)((u8 *)&T + temp * 0x18);\n    if (v != 0) {").replace("    s32 y;\n", "    s32 y;\n    s32 v;\n");
        let out = children(&held);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out.iter().all(|c| !c.contains("v = *(")) && out[2].contains("for (v = 0; T[gPage][v] != 0; v++) {"), "{}", out[2]);
        assert!(children(&held.replace("end(y)", "end(v)")).is_empty(), "the held value is read later");
    }

    #[test]
    fn while_loops_over_a_base_local_read_the_tables() {
        let two = "extern s32 gPage;\nextern s32 A[][5];\nextern s32 B[][3];\nvoid menu(void) {\n    s32 off;\n    u8 *tbl;\n    tbl = (u8 *)A;\n    off = 0;\n    while (*(s32 *)(tbl + gPage * 0x14 + off) != 0) {\n        show(*(s32 *)(tbl + gPage * 0x14 + off));\n        off += 4;\n    }\n    tbl = (u8 *)B;\n    off = 0;\n    while (*(s32 *)(tbl + gPage * 0xC + off) != 0) {\n        show(*(s32 *)(tbl + gPage * 0xC + off));\n        off += 4;\n    }\n}\n";
        let out = children(two);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("while (A[gPage][off] != 0) {\n        show(A[gPage][off]);\n        off++;") && out[0].contains("while (B[gPage][off] != 0) {\n        show(B[gPage][off]);\n        off++;"), "{}", out[0]);
    }

    #[test]
    fn a_for_loop_that_steps_the_offset_counts_the_column() {
        let out = children("extern s32 gPage;\nextern char T[];\nvoid menu(void) {\n    s32 i;\n    for (i = 0; *(s32 *)(i + ((gPage * 0x18) + T)) != 0; i += 4) {\n        show(*(s32 *)(i + ((gPage * 0x18) + T)));\n    }\n}\n");
        assert_eq!(out, ["extern s32 gPage;\nextern s32 T[][6];\nvoid menu(void) {\n    s32 i;\n    for (i = 0; T[gPage][i] != 0; i++) {\n        show(T[gPage][i]);\n    }\n}\n"]);
    }

    #[test]
    fn loops_in_two_arms_share_their_counter() {
        let walk = |table: &str| format!("        for (i = 0; *(s32 *)(i + ((gPage * 0x18) + {table})) != 0; i += 4) {{\n            show(*(s32 *)(i + ((gPage * 0x18) + {table})));\n        }}\n");
        let source = format!("extern s32 gPage;\nextern char T[];\nextern char U[];\nvoid menu(void) {{\n    s32 i;\n    if (gPage) {{\n{}    }} else {{\n{}    }}\n}}\n", walk("T"), walk("U"));
        let out = children(&source);
        assert!(out[0].contains("extern s32 T[][6];\nextern s32 U[][6];") && out[0].contains("show(T[gPage][i]);") && out[0].contains("show(U[gPage][i]);") && !out[0].contains("i += 4"), "{}", out[0]);
        // a use between them ties the first loop's count to bytes
        let used = children(&source.replace("    } else {", "        end(i);\n    } else {"));
        assert!(used.iter().all(|c| c.contains("(gPage * 0x18) + T)")), "{used:?}");
    }

    #[test]
    fn a_loop_that_reads_the_offset_otherwise_is_left() {
        assert!(children(&GUARDED.replace("y += step();", "y += step(o);")).is_empty());
        assert!(children(&GUARDED.replace("end(y)", "end(o)")).is_empty());
        assert!(children(&GUARDED.replace("(T + o + (gPage * 0x18))", "(T + o + (gPage * 0x14))")).is_empty(), "two strides");
        assert!(children(&GUARDED.replace("    }\n    end", "    } else {\n        none();\n    }\n    end")).is_empty());
    }
}
