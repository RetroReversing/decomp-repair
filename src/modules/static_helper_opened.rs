//! A call to a `static` helper with statements of its own, written out where it stands: `x = pick(a, b);` becomes
//! `{ T *p = a; u32 k = b; ...the helper's statements...; x = p; }`.
//!
//! An inlined body and the same statements in the caller compile alike but for one thing, the locals: inlined, each call has
//! new ones, which no other statement can share, lengthen or weigh. Where a target keeps a helper's value in the register of
//! something in the caller, or live past the call, the source had the statements there (or a macro). This alone changes little;
//! it is the step the register families (`shared_value_local`, `never_true_arm`, `fence_depths`) start from.
//!
//! `helper_call_expand` does the helpers that only return an expression.
use super::never_true_arm::owners;
use super::fence_depths::is_local;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, rstrip, slice, Edit};
use super::scoped_locals::read;
use super::{cs, escape, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "static_helper_opened";
const LIMIT: usize = 60;
/// The longest helper worth writing out, in characters.
const LONGEST: usize = 2400;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "static_helper_opened",
    families: &["static_helper_opened"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["beam", "local"],
    archs: &["arm", "mips"],
    directives: false,
    sdk: false,
};

/// A helper that can be written out: its result's type, parameters, locals, statements and what it returns.
struct Helper {
    kind: String,
    /// (declaration before the name, name, whether the helper sets it)
    params: Vec<(String, Text, bool)>,
    names: Vec<Text>,
    body: Text,
    result: Option<Text>,
}

fn text(chars: &[char]) -> String {
    chars.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn helper(source: &[char], name: &[char]) -> Option<Helper> {
    let l = read(source, name)?;
    let part: &View = &l.part;
    let clean = &part.clean;
    let word: String = escape(name).iter().collect();
    let head = re(&format!(r"(?:^|[;}}\n])\s*((?:static|inline|__inline__|__inline)\s[^;{{}}()]*?)\b{word}\s*\([^{{;]*\Z")).search(slice(clean, 0, part.opening), 0)?;
    let kind = text(&clean[head[2]?..head[3]?]).split(' ').filter(|w| !matches!(*w, "static" | "inline" | "__inline__" | "__inline")).collect::<Vec<_>>().join(" ");
    let end = close(clean, part.opening, '{', '}')?;
    let inside = &clean[part.opening + 1..end - 1];
    if inside.len() > LONGEST || re(r"\b(?:static|goto|asm|__asm__)\b|[;{}]\s*\w+\s*:(?!:)|#").search(inside, 0).is_some() {
        return None;
    }
    let returns = re(r"\breturn\b").find_all(inside);
    let (body, result) = match returns.len() {
        0 if kind == "void" => (inside.to_vec(), None),
        1 => {
            let at = returns[0][0]?;
            let m = re(r"return\s*([^;]*);\s*\Z").match_at(inside, at)?;
            let depth = inside[..at].iter().fold(0i32, |d, c| d + (*c == '{') as i32 - (*c == '}') as i32);
            let before = (0..at).rev().find(|&k| !py_isspace(inside[k])).map_or(';', |k| inside[k]);
            if depth != 0 || !matches!(before, ';' | '}' | '{') || m[2] == m[3] || kind == "void" {
                return None;
            }
            (inside[..at].to_vec(), Some(rstrip(&inside[m[2]?..m[3]?]).to_vec()))
        }
        _ => return None,
    };
    let mut params = vec![];
    for (k, v) in l.vars.iter().enumerate().filter(|v| v.1.param) {
        if clean[v.at.1..v.statement.1].iter().any(|c| !py_isspace(*c)) {
            return None; // an array or function pointer
        }
        let set = v.pinned || l.steps.iter().any(|s| s.writes.contains(&k));
        params.push((text(&clean[v.statement.0..v.at.0]), v.name.clone(), set));
    }
    Some(Helper { kind, params, names: l.vars.iter().map(|v| v.name.clone()).collect(), body, result })
}

fn rename(body: &[char], from: &[char], to: &[char]) -> Text {
    let word: String = escape(from).iter().collect();
    let edits: Vec<Edit> = re(&format!(r"(?<![\w.])(?<!->){word}\b")).find_all(body).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), to.to_vec())).collect();
    edit(body, &edits)
}

/// The arguments of the call whose `(` is at `open`.
fn arguments(clean: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let end = close(clean, open, '(', ')')?;
    let (mut out, mut depth, mut from) = (vec![], 0i32, open + 1);
    for k in open + 1..end {
        depth += matches!(clean[k], '(' | '[' | '{') as i32 - matches!(clean[k], ')' | ']' | '}') as i32;
        if k == end - 1 || clean[k] == ',' && depth == 0 {
            if clean[from..k].iter().any(|c| !py_isspace(*c)) {
                out.push((from, k));
            }
            from = k + 1;
        }
    }
    Some((out, end))
}

/// `*((T **) &x)`, what a parameter that took the address of a local leaves, as `x` where `x` is declared `T *`: with its address taken
/// the local can share no register.
fn read_directly(body: &[char], part: &View) -> Text {
    let through = re(&format!(r"(?<![\w)\]]\s)(?<![\w)\]])\*\s*\(\s*(?:\(\s*([\w\s]+?)\s*(\*[\s*]*)\)\s*)?&\s*({IDENT})\s*\)(?!\s*(?:\[|->|\.))"));
    let edits: Vec<Edit> = through
        .find_all(body)
        .iter()
        .filter_map(|m| {
            let name = &body[m[6]?..m[7]?];
            let word: String = escape(name).iter().collect();
            let declared = re(&format!(r"[;{{}}(,]\s*((?:(?:struct|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*\b{word}\s*(?=[;,)=])"));
            // the parameters too, which stand before the brace
            let from = (0..part.opening).rev().find(|&k| matches!(part.clean[k], ';' | '}')).unwrap_or(0);
            let d = declared.search(slice(&part.clean, 0, part.end), from)?;
            let same = m[2].is_none_or(|s| {
                let stars = body[m[4].unwrap()..m[5].unwrap()].iter().filter(|c| **c == '*').count();
                text(&body[s..m[3].unwrap()]) == text(&part.clean[d[2].unwrap()..d[3].unwrap()]) && stars == d[5].unwrap() - d[4].unwrap() + 1
            });
            same.then(|| (m[0].unwrap(), m[1].unwrap(), name.to_vec()))
        })
        .collect();
    edit(body, &edits)
}

/// `stem_N` for the call with this number, past every `stem_` the caller has: an earlier opening may have left some.
fn numbered(stem: &str, count: usize, taken: &[char]) -> String {
    let word: String = escape(&cs(stem)).iter().collect();
    let most = re(&format!(r"\b{word}_(\d+)\b")).find_all(taken).iter().filter_map(|m| taken[m[2]?..m[3]?].iter().collect::<String>().parse::<usize>().ok()).max();
    format!("{stem}_{}", most.unwrap_or(0) + count + 1)
}

/// The declarations a block starts with, and its statements with their initialisers as assignments.
fn hoisted(block: &str) -> Option<(Vec<String>, String)> {
    let chars = cs(block);
    let one = re(&format!(r"\s*((?!return\b|goto\b)(?:(?:struct|unsigned|signed|volatile)\s+)*{IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*(=[^;]*)?;"));
    // `u32 a, b;`: plain names of one type, none set
    let several = re(&format!(r"\s*((?!return\b|goto\b)(?:(?:struct|unsigned|signed|volatile)\s+)*{IDENT}\s+)({IDENT}(?:\s*,\s*{IDENT})+)\s*;"));
    let (mut at, mut names, mut sets) = (0, vec![], String::new());
    loop {
        let part = |s: usize, e: usize| chars[s..e].iter().collect::<String>();
        if let Some(m) = several.match_at(&chars, at) {
            let kind = part(m[2]?, m[3]?);
            names.extend(part(m[4]?, m[5]?).split(',').map(|n| format!("{} {}", kind.trim(), n.trim())));
            at = m[1]?;
            continue;
        }
        let Some(m) = one.match_at(&chars, at) else { break };
        let (kind, name) = (part(m[2]?, m[3]?), part(m[4]?, m[5]?));
        names.push(format!("{}{}{name}", kind.trim(), if kind.trim().ends_with('*') { "" } else { " " }));
        if let (Some(s), Some(e)) = (m[6], m[7]) {
            let value = &chars[s..e];
            // a second name after a comma, or a record's braces
            if value.contains(&'{') || !arguments(&cs(&format!("({})", part(s, e))), 0).is_some_and(|a| a.0.len() == 1) {
                return None;
            }
            sets += &format!("{name} {}; ", part(s, e).trim());
        } else if m[6].is_none() && names.is_empty() {
            return None;
        }
        at = m[1]?;
    }
    if names.is_empty() {
        return None;
    }
    Some((names, sets + chars[at..].iter().collect::<String>().trim()))
}

/// The written-out statements with the helper's result worked out in the caller's own local `to` from the start, not copied there at the
/// end: `T *e = *s; e = f(e); x = e;` as `x = (T *) *s; x = (T *) f(x);`. One value is then in one register all the way, which no copy gives
/// when the helper's local is allocated first. `None` when the local is used in a way this does not follow.
fn worked_out_in(block: &str, local: &str, to: &str, kind: &str) -> Option<String> {
    let (declared, body) = hoisted(block)?;
    let chars = cs(&body);
    let word: String = escape(&cs(local)).iter().collect();
    let mine = re(&format!(r"([\w\s]+?\**)\s*\b{word}\Z"));
    let own = declared.iter().find_map(|d| mine.match_at(&cs(d), 0).map(|m| text(&cs(d)[m[2].unwrap()..m[3].unwrap()])))?;
    let rest: String = declared.iter().filter(|d| mine.match_at(&cs(d), 0).is_none()).map(|d| format!("{d}; ")).collect();
    let plain = |t: &str| t.replace(' ', "");
    let alike = plain(&own) == plain(kind);
    let read = if alike { to.to_string() } else { format!("(({own}) {to})") };
    // a step or an address of it is not an assignment this follows; `a & e` is only a use
    let name = format!(r"(?<![\w.>]){word}\b");
    if re(&format!(r"(?:\+\+|--)\s*{name}|{name}\s*(?:\+\+|--)|(?:^|[^\w)\]\s&]|\breturn)\s*&\s*{name}|{name}\s*(?:/|%)=")).search(&chars, 0).is_some() {
        return None;
    }
    let set = re(&format!(r"{name}\s*([-+|&^*]|<<|>>)?=(?!=)\s*"));
    let uses = |part: &[char]| -> String { rename(part, &cs(local), &cs(&read)).iter().collect() };
    let (mut out, mut at) = (rest, 0);
    while let Some(m) = set.search(&chars, at) {
        let (start, value) = (m[0]?, m[1]?);
        // a statement of its own, not a part of an expression
        let before = (0..start).rev().find(|&k| !py_isspace(chars[k])).map_or(';', |k| chars[k]);
        let end = (value..chars.len()).find(|&k| chars[k] == ';')?;
        if !matches!(before, ';' | '{' | '}' | ')') || set.search(slice(&chars, 0, end), value).is_some() {
            return None;
        }
        let mut given = uses(&chars[value..end]).trim().to_string();
        if let Some(s) = m[2] {
            given = format!("{read} {} ({given})", chars[s..m[3]?].iter().collect::<String>());
        }
        out += &uses(&chars[at..start]);
        out += &if alike { format!("{to} = {given};") } else { format!("{to} = ({kind}) ({given});") };
        at = end + 1;
    }
    Some(out + &uses(&chars[at..]))
}

/// The edits that write one call out; `plain`: an argument that is a name or a number stands for a parameter the helper never sets.
fn opened(part: &View, h: &Helper, at: usize, open: usize, count: usize, plain: bool, hoist: bool, into: &[(String, String)], taken: &[char]) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let (args, end) = arguments(clean, open)?;
    if args.len() != h.params.len() {
        return None;
    }
    // the statement the call is in
    let mut start = at;
    let mut depth = 0i32;
    while start > part.opening + 1 {
        let c = clean[start - 1];
        if depth == 0 && matches!(c, ';' | '{' | '}') {
            break;
        }
        depth += matches!(c, ')' | ']') as i32 - matches!(c, '(' | '[') as i32;
        if depth < 0 {
            depth = 0; // inside a condition or another call: seen below
        }
        start -= 1;
    }
    while py_isspace(clean[start]) {
        start += 1;
    }
    // `if (c) call(...)`: the statement proper starts behind the condition
    let mut lead_from = start;
    while let Some(m) = re(r"(?:if|while|for|switch)\s*\(|else\b\s*|do\b\s*").match_at(clean, lead_from) {
        let stop = if clean[m[1].unwrap() - 1] == '(' { close(clean, m[1].unwrap() - 1, '(', ')')? } else { m[1].unwrap() };
        if stop > at {
            break;
        }
        lead_from = stop;
        while py_isspace(clean[lead_from]) {
            lead_from += 1;
        }
    }
    let stop = (end..part.end).find(|&k| clean[k] == ';')?;
    let mut body = h.body.clone();
    let mut result = h.result.clone();
    let mut names: Vec<(Text, Text)> = vec![];
    for n in &h.names {
        let word: String = escape(n).iter().collect();
        if re(&format!(r"\b{word}\b")).search(taken, 0).is_some() || count > 0 {
            names.push((n.clone(), cs(&numbered(&n.iter().collect::<String>(), count, taken))));
        }
    }
    let mut binds = String::new();
    for ((kind, name, set), &(s, e)) in h.params.iter().zip(&args) {
        let arg: String = part.source[s..e].iter().collect::<String>().trim().to_string();
        let simple = re(&format!(r"(?:\(\s*[\w\s]+\*[\s*]*\)\s*)?&\s*{IDENT}\Z|{IDENT}\Z|0[xX][0-9a-fA-F]+\Z|\d+\Z")).match_at(&cs(&arg), 0).is_some();
        if plain && simple && !set {
            names.retain(|n| n.0 != *name);
            // the name the argument has may be a local of the helper: that one is renamed below, before this
            names.push((name.clone(), cs(&format!("({arg})"))));
        } else {
            let own = names.iter().find(|n| n.0 == *name).map_or(name.clone(), |n| n.1.clone());
            binds += &format!("{kind}{}{} = {arg}; ", if kind.ends_with('*') { "" } else { " " }, own.iter().collect::<String>());
        }
    }
    names.sort_by_key(|n| n.1[0] == '(');
    for (from, to) in &names {
        body = rename(&body, from, to);
        result = result.map(|r| rename(&r, from, to));
    }
    if plain {
        (body, result) = (read_directly(&body, part), result.map(|r| read_directly(&r, part)));
    }
    let mut body: String = body.iter().collect::<String>().trim().to_string();
    let mut above = vec![];
    if hoist {
        let (declared, rest) = hoisted(&format!("{binds}{body}"))?;
        above = declared.into_iter().map(|d| (part.opening + 1, part.opening + 1, cs(&format!("\n    {d};")))).collect();
        (binds, body) = (String::new(), rest);
    }
    let with = |edits: Vec<Edit>| -> Option<Vec<Edit>> { Some(above.iter().cloned().chain(edits).collect()) };
    let after = (end..=stop).find(|&k| !py_isspace(clean[k]))?;
    if lead_from == at && after == stop && into.is_empty() {
        return with(vec![(at, stop + 1, cs(&format!("{{ {binds}{body} }}")))]);
    }
    let result: String = result?.iter().collect::<String>().trim().to_string();
    // `x = helper(..);`, the target a plain place
    let assigned = re(&format!(r"({IDENT}(?:(?:->|\.){IDENT})*)\s*=\s*(\([\w\s]+\**\s*\)\s*)?\Z")).match_at(slice(clean, 0, at), lead_from);
    if let (Some(m), true) = (assigned, after == stop) {
        let (target, cast) = (text(&clean[m[2].unwrap()..m[3].unwrap()]), m[4].map_or(String::new(), |s| text(&clean[s..m[5].unwrap()])));
        // the value itself: its casts say nothing to a word
        let value = re(&format!(r"(?:\(\s*[\w\s]+\**\s*\)\s*)*({IDENT})\s*\Z")).match_at(&cs(&result), 0).map(|m| cs(&result)[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>());
        if let (Some((_, kind)), Some(local)) = (into.iter().find(|v| v.0 == target), value) {
            let block = format!("{binds}{body}");
            // an argument that names the local still means its old value
            let named = re(&format!(r"(?<![\w.>]){target}\b")).search(&cs(&block), 0).is_some();
            return if named { None } else { with(vec![(lead_from, stop + 1, cs(&format!("{{ {} }}", worked_out_in(&block, &local, &target, kind)?)))]) };
        }
        if !into.is_empty() {
            return None;
        }
        let first = target.split(['-', '.']).next().unwrap_or("").trim().to_string();
        if !names.iter().any(|n| n.1.iter().collect::<String>() == first) {
            return with(vec![(lead_from, stop + 1, cs(&format!("{{ {binds}{body} {target} = {cast}({result}); }}")))]);
        }
    }
    if !into.is_empty() {
        return None;
    }
    // anywhere else: the result in a local of its own first, when nothing is done before the call
    let ahead = &clean[lead_from..at];
    let loops = re(r"\b(?:while|for|do|case|default|else)\b").search(ahead, 0).is_some();
    // a call already closed was made first; one still open is made after its arguments
    let done = re(r"[\w\])]\s*\([^()]*\)|&&|\|\||\?|\+\+|--|=\s*[^=]*=").search(&rename(ahead, &cs("if"), &[]), 0).is_some();
    let declares = re(&format!(r"(?:(?:struct|unsigned|signed|const|volatile)\s+)*{IDENT}[\s*]+{IDENT}\s*(?:=|,)")).match_at(clean, start).is_some() && re(r"return\b").match_at(clean, start).is_none();
    if loops || done {
        return None;
    }
    if declares && lead_from == start {
        // `T *p = helper(..)->m;`, the last declaration of its block: the declaration first, then the statements and the assignment
        let m = re(&format!(r"((?:(?:struct|unsigned|signed|const|volatile)\s+)*{IDENT}[\s*]+)({IDENT})\s*(=)")).match_at(clean, start)?;
        let next = (stop + 1..part.end).find(|&k| !py_isspace(clean[k]))?;
        let more = re(&format!(r"(?!return\b|goto\b)(?:(?:struct|unsigned|signed|const|volatile)\s+)*{IDENT}(?:\s+\**\s*|\s*\*+\s*){IDENT}\s*[=;,\[]")).match_at(clean, next).is_some();
        let mut depth = 0i32;
        let several = clean[m[6]?..stop].iter().any(|c| {
            depth += matches!(c, '(' | '[' | '{') as i32 - matches!(c, ')' | ']' | '}') as i32;
            *c == ',' && depth == 0
        });
        if more || several || m[1]? > at {
            return None;
        }
        let (kind, name): (String, String) = (clean[start..m[3]?].iter().collect(), clean[m[4]?..m[5]?].iter().collect());
        let own = numbered("result", count, taken);
        return with(vec![
            (part.opening + 1, part.opening + 1, cs(&format!("\n    {}{}{own};", h.kind, if h.kind.ends_with('*') { "" } else { " " }))),
            (start, m[7]?, cs(&format!("{kind}{name}; {{ {binds}{body} {own} = {result}; }} {name} ="))),
            (at, end, cs(&own)),
        ]);
    }
    let own = numbered("result", count, taken);
    // the one statement of a loop or an arm: a block of its own
    let (from, more) = if lead_from != start { ("{ ", " }") } else { ("", "") };
    with(vec![
        (part.opening + 1, part.opening + 1, cs(&format!("\n    {}{}{own};", h.kind, if h.kind.ends_with('*') { "" } else { " " }))),
        (lead_from, lead_from, cs(&format!("{from}{{ {binds}{body} {own} = {result}; }} "))),
        (at, end, cs(&own)),
        (stop + 1, stop + 1, cs(more)),
    ])
}

/// The calls in the function first, then those its own static helpers make.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    owners(source, name).iter().flat_map(|owner| owned(source, owner)).take(LIMIT).collect()
}

fn owned(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut calls: Vec<(Text, usize, usize)> = vec![];
    for m in finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*\(")), clean, part.opening, part.end) {
        let callee = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
        if view(source, &callee).is_some_and(|h| is_local(&h)) {
            calls.push((callee, m[0].unwrap(), m[1].unwrap() - 1));
        }
    }
    let mut known: Vec<(Text, Option<Helper>)> = vec![];
    for (callee, _, _) in &calls {
        if !known.iter().any(|k| k.0 == *callee) {
            known.push((callee.clone(), helper(source, callee)));
        }
    }
    let of = |callee: &Text| known.iter().find(|k| k.0 == *callee).and_then(|k| k.1.as_ref());
    // the caller's words; a helper's own names must not hide them
    let taken = slice(clean, part.opening, part.end).to_vec();
    let mut out: Vec<Text> = vec![];
    // the caller's word-sized locals, and how each is declared
    let words: Vec<(String, String)> = read(source, name)
        .map(|l| l.vars.iter().filter(|v| !v.pinned && v.bytes() == Some(4)).map(|v| (v.name.iter().collect(), v.spelled())).collect())
        .unwrap_or_default();
    let shapes = [(false, false, false, false), (true, false, false, false), (false, true, false, false), (true, true, false, false), (false, true, true, false), (false, false, false, true), (true, false, false, true)];
    for (plain, hoist, shared, into) in shapes {
        if into && words.is_empty() {
            continue;
        }
        // every call of the function, then of one helper, then one by one
        let mut groups: Vec<Vec<usize>> = vec![];
        if known.len() > 1 {
            groups.push((0..calls.len()).collect());
        }
        for (callee, _) in &known {
            groups.push((0..calls.len()).filter(|&k| calls[k].0 == *callee).collect());
        }
        if calls.len() > 1 {
            groups.extend((0..calls.len()).map(|k| vec![k]));
        }
        for group in groups {
            if shared && group.len() < 2 {
                continue;
            }
            let mut edits: Vec<Edit> = vec![];
            for (n, &k) in group.iter().enumerate() {
                let (callee, at, open) = &calls[k];
                let Some(h) = of(callee) else { continue };
                if let Some(more) = opened(&part, h, *at, *open, if group.len() > 1 && !shared { n } else { 0 }, plain, hoist, if into { &words } else { &[] }, &taken) {
                    // two calls in one statement: the first only
                    // locals the calls share are declared once
                    let more: Vec<Edit> = more.into_iter().filter(|m| m.0 != part.opening + 1 || m.0 != m.1 || !edits.contains(m)).collect();
                    if more.iter().all(|m| edits.iter().all(|e| m.1 <= e.0 || e.1 <= m.0) && (m.0 == part.opening + 1 || edits.iter().all(|e| e.0 != m.0))) {
                        edits.extend(more);
                    }
                }
            }
            if !edits.is_empty() {
                out.push(edit(source, &edits));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.into_iter().filter(|t| seen.insert(t.clone())).take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "static_helper_opened.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    const PICK: &str = "static inline T *pick(T *p, u32 k) {\n    u32 n = p->n;\n    if (n) p = p->next + k;\n    return p;\n}\n";

    #[test]
    fn an_assigned_call_is_its_statements_and_the_assignment() {
        let out = all(&format!("{PICK}void f(T *a) {{\n    T *x;\n    x = pick(a, 3);\n    g(x);\n}}\n"));
        assert!(out[0].contains("{ T *p = a; u32 k = 3; u32 n = p->n;\n    if (n) p = p->next + k; x = (p); }\n    g(x);"), "{}", out[0]);
        assert!(out[1].contains("{ T *p = a; u32 n = p->n;\n    if (n) p = p->next + (3); x = (p); }"), "{}", out[1]);
    }

    #[test]
    fn a_name_the_caller_has_is_changed_in_the_helper() {
        let out = all(&format!("{PICK}void f(T *p) {{\n    T *x;\n    x = pick(p, 3);\n    g(x, p);\n}}\n"));
        assert!(out[0].contains("{ T *p_1 = p; u32 k = 3; u32 n = p_1->n;\n    if (n) p_1 = p_1->next + k; x = (p_1); }"), "{}", out[0]);
    }

    #[test]
    fn a_result_used_in_place_is_set_before_the_statement() {
        let out = all(&format!("{PICK}void f(T *a) {{\n    pick(a, 1)->m = 4;\n    if (pick(a, 2)->m) g(a);\n    if (a && pick(a, 3)->m) h(a);\n}}\n"));
        assert!(out[0].contains("T *result_1;") && out[0].contains("result_1 = p; } result_1->m = 4;") && out[0].contains("result_2 = p_2; } if (result_2->m) g(a);"), "{}", out[0]);
        assert!(out.iter().all(|t| t.contains("a && pick(a, 3)")), "a call that may not be made stays");
    }

    #[test]
    fn a_loops_only_statement_gets_a_block() {
        let out = all(&format!("{PICK}void f(T *a, s32 i) {{\n    for (; i; i--)\n        *pick(a, i) |= 4;\n}}\n"));
        assert!(out[0].contains("for (; i; i--)\n        { { T *p = a;") && out[0].contains("result_1 = p; } *result_1 |= 4; }\n}"), "{}", out[0]);
    }

    #[test]
    fn the_helpers_locals_can_be_the_functions_and_shared_by_two_calls() {
        let out = all(&format!("{PICK}void f(T *a, T *x) {{\n    x = pick(a, 3);\n    x = pick(x, 4);\n}}\n"));
        assert!(out.iter().any(|t| t.contains("T *p;\n    u32 k;\n    u32 n;\n    { p = a; k = 3; n = p->n; if (n) p = p->next + k; x = (p); }\n    { p = x; k = 4; n = p->n;")), "{out:#?}");
    }

    #[test]
    fn the_result_can_be_worked_out_in_the_callers_own_local() {
        let find = "static inline void *find(u16 **s, int *b) {\n    u32 e; u32 k;\n    e = (u32) *s; k = *b;\n    if (e) { e = *(u16 *) e; e += k; }\n    return (void *) e;\n}\n";
        let out = all(&format!("{find}{PICK}void f(T *a) {{\n    T *x;\n    x = (T *) find(&S, &B);\n    a = pick(x, 3);\n    x = pick(x, 3);\n    g(x, a);\n}}\n"));
        let want = "k = *b;\n    if (((u32) x)) { x = (T *) (*(u16 *) ((u32) x)); x = (T *) (((u32) x) + (k)); } }";
        assert!(out.iter().any(|t| t.contains("x = (T *) ((u32) *s); ") && t.contains(want) && !t.contains("x = (T *) ((void *)")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("{ u32 k; u32 n; a = x; k = 3; n = a->n; if (n) a = a->next + k; }")), "{out:#?}");
        // the argument is the local itself: its old value is still read
        assert!(!out.iter().any(|t| t.contains("{ x = x;")), "{out:#?}");
    }

    #[test]
    fn a_local_whose_address_was_passed_is_read_itself() {
        let pick = "static inline u16 *at(u16 **s, u32 *b) {\n    u16 *e;\n    e = *s;\n    if (e) e = (u16 *) (*e + *b);\n    return e;\n}\n";
        let out = all(&format!("extern s32 D;\n{pick}void f(u16 *a) {{\n    u16 *x; u8 *w;\n    x = at((u16 **)&a, (u32 *)&D);\n    g(x);\n    x = at((u16 **)&w, (u32 *)&D);\n    g(x);\n}}\n"));
        assert!(out.iter().any(|t| t.contains("{ x = a;\n    if (x) x = (u16 *) (*x + *((u32 *)&D)); }")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains("= w;")), "another type stays: {out:#?}");
    }

    #[test]
    fn a_second_opening_does_not_take_a_name_of_the_first() {
        let source = format!("{PICK}static inline void both(T *p) {{\n    T *q;\n    q = pick(p, 3);\n    g(q);\n}}\nvoid f(T *p) {{\n    both(p);\n    both(p->next);\n}}\n");
        let once = all(&source);
        let once = once.iter().find(|t| t.contains("T *p_1 = p;") && t.contains("T *p_2 = p->next;")).unwrap();
        for text in all(once) {
            for n in 1..9 {
                assert!(!text.contains(&format!("T *p_{n} = p_{n};")), "{text}");
            }
        }
    }

    #[test]
    fn a_line_of_several_names_goes_to_the_functions_top_too() {
        let helper = "static inline void put(T *o, u8 n) {\n    T *q; u32 a, b;\n    a = o->a; b = 0; q = o->q; q->c = b; D = n;\n}\n";
        let out = all(&format!("{helper}void f(T *t, u8 k) {{\n    put(t, k);\n    put(t, 2);\n}}\n"));
        let names = ["T *q;", "T *q_2;", "u32 a;", "u32 a_2;", "u32 b;", "u32 b_2;"].map(|n| format!("    {n}\n")).concat();
        let want = format!("{names}    {{ a = (t)->a; b = 0; q = (t)->q; q->c = b; D = (k); }}\n    {{ a_2 = (t)->a; b_2 = 0; q_2 = (t)->q; q_2->c = b_2; D = (2); }}\n");
        assert!(out.iter().any(|t| t.contains(&want)), "{out:#?}");
    }

    #[test]
    fn a_declaration_is_split_when_it_is_the_last_of_its_block() {
        let out = all(&format!("{PICK}void f(T *a) {{\n    {{ u8 *q = (u8 *) pick(a, 1)->m + 4; *q = 0; }}\n    {{ u8 *r = pick(a, 2)->m; u8 k = 1; *r = k; }}\n}}\n"));
        assert!(out[0].contains("{ u8 *q; { T *p = a;") && out[0].contains("result_1 = p; } q = (u8 *) result_1->m + 4; *q = 0; }") && out[0].contains("u8 *r = pick(a, 2)->m;"), "{}", out[0]);
    }

    #[test]
    fn a_void_helper_under_an_if_stays_one_statement() {
        let out = all("static inline void put(T *o, u8 v) {\n    o->a = v;\n    o->b = 0;\n}\nvoid f(T *a) {\n    if (a->x) put(a, a->y); else put(a, 1);\n}\n");
        assert!(out[0].contains("if (a->x) { T *o = a; u8 v = a->y; o->a = v;\n    o->b = 0; } else { T *o_2 = a;"), "{}", out[0]);
    }

    #[test]
    fn a_long_void_helper_with_a_loop_is_opened_at_its_one_call() {
        let long = "        if (p->k < r) {\n            p->n = n;\n            n++;\n        }\n".repeat(20);
        assert!(long.len() > 900);
        let out = all(&format!("static inline void walk(T *p, f32 r) {{\n    s32 n = 0;\n    do {{\n        if (n > 9) break;\n{long}        p = p->next;\n    }} while (p != 0);\n    D = n;\n}}\nvoid f(T *p, f32 r) {{\n    if (p->k < r) {{\n        walk(p, r);\n    }}\n}}\n"));
        assert!(out[1].contains("        { T *p_1 = p; s32 n = 0;\n    do {") && out[1].contains("if (p_1->k < (r)) {") && !out[1].contains("walk(p, r);"), "{}", out[1]);
        assert!(REPAIR_META.archs.contains(&"mips"));
    }

    #[test]
    fn helpers_that_return_early_are_left() {
        assert!(all("static inline s32 pick(s32 a) {\n    if (a) return 1;\n    return a + 2;\n}\ns32 f(s32 a) {\n    a = pick(a);\n    return a;\n}\n").is_empty());
    }
}
