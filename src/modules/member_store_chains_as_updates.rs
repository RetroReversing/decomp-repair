//! member_store_chains_as_updates: record members a draft stores two or three times through a chain of temporaries,
//! written as the copies and compound updates the chain stands for.
//!
//! ```text
//! t0 = o->x;                         dir.x = o->dx;
//! pos.x = t0;                        pos.x = o->x;
//! d0 = o->dx;                 ->     p.x = pos.x;
//! dir.x = d0;                        p.x += dir.x * K;
//! t1 = t0 + (d0 * K);                p.x -= J;
//! p.x = t0;
//! p.x = t1;
//! t2 = t1 - J;
//! p.x = t2;
//! if (t2 > 0.0) ...                  if (p.x > 0.0) ...
//! ```
//!
//! A source that copies a vector and then adds to it member by member (`p = pos; p.x += dir.x * K; ...`) stores each
//! member once per statement. m2c names every value a temporary and writes every store with the temporary that holds
//! it, in the order the scheduler left them, so the chain is only in the temporaries' definitions: the second value of
//! `p.x` is the first plus something. This follows the values: a member stored once keeps its value for good and is
//! what later statements read (`pos.x`, `dir.x`); a later store of a member whose value is its previous one `+`, `-`,
//! `*` or `/` something becomes the compound update; a first store of a value another member holds becomes the copy.
//! The statements are written round by round: the members stored once, then every other member's first store, its
//! second, its third, each round record by record in the records' member order. A temporary read after the run is
//! read from the member that ends with its value.
//!
//! One child, and only when at least one compound update comes out. The run is a straight line of temporaries'
//! definitions and stores to members of record locals whose address is never taken, with no call and no read of
//! those records in it, so the order of its loads is free. Case: a 201-instruction N64 lane test over four 3-double
//! records (SN GCC 2.8.1 -O2 -mfp32), on scalar_doubles_vec3's child: 3965 -> 3187.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_store_chains_as_updates",
    families: &["member_store_chains_as_updates"],
    needs: &["source", "name", "header"],
    order: 123,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "member_store_chains_as_updates";

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// Byte positions of the whole word `word` in `text`, a member of that name left out.
fn hits(text: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    for (i, _) in text.match_indices(word) {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            continue;
        }
        let head = text[..i].trim_end();
        if head.ends_with('.') || head.ends_with("->") {
            continue;
        }
        out.push(i);
    }
    out
}

/// The braces of the body of `name`'s definition.
fn definition(src: &str, name: &str) -> Option<(usize, usize)> {
    for at in hits(src, name) {
        if !src[at + name.len()..].trim_start().starts_with('(') {
            continue;
        }
        let mut depth = 0i32;
        let mut close = None;
        for (i, c) in src[at..].char_indices() {
            depth += i32::from(c == '(') - i32::from(c == ')');
            if c == ')' && depth == 0 {
                close = Some(at + i);
                break;
            }
        }
        let close = close?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let brace = src.len() - after.len();
        let mut depth = 0i32;
        for (i, c) in src[brace..].char_indices() {
            depth += i32::from(c == '{') - i32::from(c == '}');
            if c == '}' && depth == 0 {
                return Some((brace, brace + i));
            }
        }
    }
    None
}

/// The statements of a block's inside, as byte ranges without the blanks before them. A statement with braces of its
/// own is one range. None when a brace or parenthesis is left open.
fn statements(inside: &str) -> Option<Vec<(usize, usize)>> {
    let bytes = inside.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        let (mut paren, mut brace) = (0i32, 0i32);
        loop {
            let c = *bytes.get(i)?;
            i += 1;
            match c {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' => brace += 1,
                b'}' => {
                    brace -= 1;
                    if brace == 0 && paren == 0 {
                        let rest = inside[i..].trim_start();
                        let word = |w: &str| rest.starts_with(w) && !rest[w.len()..].starts_with(is_ident);
                        if !(word("else") || (inside[start..].starts_with("do") && word("while"))) {
                            break;
                        }
                    }
                }
                b';' if paren == 0 && brace == 0 => break,
                _ => {}
            }
            if paren < 0 || brace < 0 {
                return None;
            }
        }
        out.push((start, i));
    }
    Some(out)
}

/// The order of a record type's members, read from its `typedef struct { ... } ty;` in `text`.
fn member_order(text: &str, ty: &str) -> Option<Vec<String>> {
    for at in hits(text, ty) {
        let head = text[..at].trim_end();
        if !head.ends_with('}') || !text[at + ty.len()..].trim_start().starts_with(';') {
            continue;
        }
        let open = head.rfind('{')?;
        let inside = &head[open + 1..head.len() - 1];
        if inside.contains(['{', '(', ':']) {
            return None;
        }
        let mut out = vec![];
        for decl in inside.split(';') {
            let decl = decl.trim();
            if decl.is_empty() {
                continue;
            }
            let (_, names) = decl.split_once(char::is_whitespace)?;
            for n in names.split(',') {
                let n = n.trim().trim_start_matches('*');
                let n = n.split('[').next().unwrap_or(n).trim();
                if !is_name(n) {
                    return None;
                }
                out.push(n.to_string());
            }
        }
        return Some(out);
    }
    None
}

/// `T name;` and nothing else: (T, name).
fn declaration(stmt: &str) -> Option<(&str, &str)> {
    let words: Vec<&str> = stmt.strip_suffix(';')?.split_whitespace().collect();
    match words[..] {
        [ty, name] if is_name(ty) && is_name(name) => Some((ty, name)),
        _ => None,
    }
}

/// A declaration without a value, `f64 t;` or `u8 *p;` or `s32 v[4];`.
fn declares(stmt: &str) -> bool {
    let Some(decl) = stmt.strip_suffix(';') else { return false };
    let words: Vec<&str> = decl.split_whitespace().collect();
    words.len() >= 2
        && !matches!(words[0], "return" | "goto")
        && decl.chars().all(|c| is_ident(c) || c.is_whitespace() || matches!(c, '*' | '[' | ']' | ','))
}

/// `text` without the parentheses that wrap all of it, and without the blanks round it.
fn unwrapped(text: &str) -> &str {
    let mut t = text.trim();
    while t.starts_with('(') && t.ends_with(')') {
        let mut depth = 0i32;
        let early = t[..t.len() - 1].chars().any(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        });
        if early {
            break;
        }
        t = t[1..t.len() - 1].trim();
    }
    t
}

/// The characters of `text` that stand outside every parenthesis and bracket.
fn outside(text: &str) -> String {
    let mut depth = 0i32;
    let mut out = String::new();
    for c in text.chars() {
        if matches!(c, '(' | '[') {
            depth += 1;
        } else if matches!(c, ')' | ']') {
            depth -= 1;
        } else if depth == 0 {
            out.push(c);
        }
    }
    out
}

/// A name, a number, a call, a member: something that needs no parentheses where it is written into an expression.
fn atomic(text: &str) -> bool {
    !outside(unwrapped(text)).contains(|c: char| !(is_ident(c) || c == '.'))
}

/// The value read by `left op right` at the top of `text`, for the last `+` or `-` (else the last `*` or `/`) there:
/// (left, op, right). None when an operator of lower precedence stands at the top.
fn last_step(text: &str) -> Option<(&str, char, &str)> {
    let t = unwrapped(text);
    if outside(t).contains(['<', '>', '=', '?', ':', '&', '|', '^', ',', '!', '%']) {
        return None;
    }
    for ops in [[" + ", " - "], [" * ", " / "]] {
        let mut depth = 0i32;
        let mut found = None;
        for (i, c) in t.char_indices() {
            if matches!(c, '(' | '[') {
                depth += 1;
            } else if matches!(c, ')' | ']') {
                depth -= 1;
            } else if depth == 0 && i > 0 {
                if let Some(op) = ops.iter().find(|op| t[i..].starts_with(**op)) {
                    found = Some((i, op.chars().nth(1)?));
                }
            }
        }
        if let Some((i, op)) = found {
            return Some((&t[..i], op, &t[i + 3..]));
        }
    }
    None
}

/// An expression a run may hold: no call but m2c's field macro, no assignment, no step, no literal text.
fn pure(expr: &str) -> bool {
    if expr.contains(['{', '}', '"', '\'', '=', ';']) || expr.contains("++") || expr.contains("--") {
        return false;
    }
    let mut word = String::new();
    for c in expr.chars() {
        if is_ident(c) {
            word.push(c);
            continue;
        }
        if c == '(' && is_name(&word) && word != "M2C_FIELD" && word != "sizeof" {
            return false;
        }
        if !c.is_whitespace() {
            word.clear();
        }
    }
    true
}

/// `expr` with each whole-word name `of` knows written as what `of` gives for it.
fn substituted(expr: &str, of: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let member = out.trim_end().ends_with('.') || out.trim_end().ends_with("->");
        match (!member).then(|| of(word)).flatten() {
            Some(value) => out.push_str(&value),
            None => out.push_str(word),
        }
        word.clear();
    };
    for c in expr.chars() {
        if is_ident(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

struct Run<'a> {
    /// A temporary and its definition, in the order they are defined.
    temps: Vec<(&'a str, &'a str)>,
    /// A member (`rec.m`) and the values stored into it, in order.
    members: Vec<(String, Vec<&'a str>)>,
}

impl Run<'_> {
    fn temp(&self, name: &str) -> Option<&str> {
        self.temps.iter().find(|t| t.0 == name).map(|t| t.1)
    }

    /// The value of `expr` with every temporary written out: what two expressions are compared by.
    fn value(&self, expr: &str) -> String {
        let e = unwrapped(expr);
        if let Some(def) = self.temp(e) {
            return self.value(def);
        }
        let full = substituted(e, &|w| {
            self.temp(w).map(|def| {
                let v = self.value(def);
                if atomic(&v) { v } else { format!("({v})") }
            })
        });
        full.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// `expr` as it is written once the members in `homes` hold their values: (value, member).
    fn written(&self, expr: &str, homes: &[(String, String)]) -> String {
        let e = unwrapped(expr);
        let home = |text: &str| homes.iter().find(|h| h.0 == self.value(text)).map(|h| h.1.clone());
        if let Some(member) = home(e) {
            return member;
        }
        if let Some(def) = self.temp(e) {
            return self.written(def, homes);
        }
        let out = substituted(e, &|w| {
            let def = self.temp(w)?;
            Some(home(w).unwrap_or_else(|| {
                let inner = self.written(def, homes);
                if atomic(&inner) { inner } else { format!("({inner})") }
            }))
        });
        unwrapped(&out).to_string()
    }
}

/// Whether `text` writes `name` (a local or `rec.m`): an assignment, a compound one, a step, or its address taken.
fn writes(text: &str, name: &str) -> usize {
    let mut n = 0;
    let key = name.split('.').next().unwrap_or(name);
    for at in hits(text, key) {
        if !text[at..].starts_with(name) || text[at + name.len()..].starts_with(is_ident) {
            continue;
        }
        let after = text[at + name.len()..].trim_start();
        let before = text[..at].trim_end();
        let assigned = (after.starts_with('=') && !after.starts_with("=="))
            || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "%=", "<<=", ">>=", "++", "--"].iter().any(|op| after.starts_with(op))
            || before.ends_with("++")
            || before.ends_with("--")
            || (before.ends_with('&') && !before.ends_with("&&"));
        n += usize::from(assigned);
    }
    n
}

fn rewritten(body: &str, types: &str) -> Option<String> {
    let inside = &body[1..body.len() - 1];
    let ranges = statements(inside)?;
    let text = |r: &(usize, usize)| &inside[r.0..r.1];
    // The locals declared at the head of the body: (type, name).
    let head = ranges.iter().take_while(|r| declares(text(r))).count();
    let locals: Vec<(&str, &str)> = ranges[..head].iter().filter_map(|r| declaration(text(r))).collect();
    let local = |name: &str| locals.iter().find(|l| l.1 == name);
    // The run: the first straight line of temporaries' definitions and stores to record locals' members.
    let mut run = Run { temps: vec![], members: vec![] };
    let mut span: Option<(usize, usize)> = None;
    let mut parts: Vec<(usize, &str, bool)> = vec![]; // (statement, what it sets, a member)
    for (i, r) in ranges.iter().enumerate().skip(head) {
        let part = text(r).strip_suffix(';').and_then(|s| s.split_once(" = ")).and_then(|(to, value)| {
            let to = to.trim();
            if !pure(value) {
                return None;
            }
            if local(to).is_some() {
                return (writes(body, to) == 1).then_some((to, value, false));
            }
            let (rec, member) = to.split_once('.')?;
            (local(rec).is_some() && is_name(member)).then_some((to, value, true))
        });
        let Some((to, value, member)) = part else {
            if span.is_some() {
                break;
            }
            continue;
        };
        if member {
            match run.members.iter_mut().find(|m| m.0 == to) {
                Some(m) => m.1.push(value),
                None => run.members.push((to.to_string(), vec![value])),
            }
        } else {
            run.temps.push((to, value));
        }
        parts.push((i, to, member));
        span = Some((span.map_or(i, |s| s.0), i));
    }
    span?;
    // The run begins and ends with a statement the stores need: a temporary nothing stored reads stays where it is.
    let mut needed: Vec<&str> = vec![];
    let mut reads: Vec<&str> = run.members.iter().flat_map(|m| m.1.iter().copied()).collect();
    while let Some(expr) = reads.pop() {
        for (t, def) in &run.temps {
            if !needed.contains(t) && !hits(expr, t).is_empty() {
                needed.push(t);
                reads.push(def);
            }
        }
    }
    let wanted = |p: &&(usize, &str, bool)| p.2 || needed.contains(&p.1);
    let (first, last) = (parts.iter().find(wanted)?.0, parts.iter().rev().find(wanted)?.0);
    let outside_run: Vec<&str> = parts.iter().filter(|p| p.0 < first || p.0 > last).map(|p| p.1).collect();
    run.temps.retain(|t| !outside_run.contains(&t.0));
    let (start, end) = (ranges[first].0, ranges[last].1);
    let region = &inside[start..end];
    if region.contains("/*") || region.contains("//") || region.contains('#') || !run.members.iter().any(|m| m.1.len() > 1) {
        return None;
    }
    let records: Vec<&str> = {
        let mut seen: Vec<&str> = vec![];
        for m in &run.members {
            let rec = m.0.split('.').next()?;
            if !seen.contains(&rec) {
                seen.push(rec);
            }
        }
        seen
    };
    // The run's loads may move: it never reads the records it fills, their address is taken nowhere, and each
    // temporary is set once in the whole function and unknown before the run.
    for rec in &records {
        let reads = run.temps.iter().map(|t| t.1).chain(run.members.iter().flat_map(|m| m.1.iter().copied()));
        if reads.into_iter().any(|e| !hits(e, rec).is_empty()) || writes(body, rec) != 0 {
            return None;
        }
    }
    for (t, _) in &run.temps {
        if !hits(&inside[ranges[head].0..start], t).is_empty() {
            return None;
        }
    }
    // Members in the order of their records' types, records in the order the run first stores them.
    let place = |member: &str| -> (usize, usize) {
        let (rec, m) = member.split_once('.').unwrap_or((member, ""));
        let r = records.iter().position(|x| *x == rec).unwrap_or(0);
        let order = local(rec).and_then(|l| member_order(types, l.0));
        let k = order.and_then(|o| o.iter().position(|n| n == m));
        (r, k.unwrap_or_else(|| run.members.iter().position(|x| x.0 == member).unwrap_or(0) + 64))
    };
    let mut once: Vec<&(String, Vec<&str>)> = run.members.iter().filter(|m| m.1.len() == 1).collect();
    let mut many: Vec<&(String, Vec<&str>)> = run.members.iter().filter(|m| m.1.len() > 1).collect();
    once.sort_by_key(|m| place(&m.0));
    many.sort_by_key(|m| place(&m.0));
    let mut homes: Vec<(String, String)> = vec![];
    let mut lines: Vec<String> = vec![];
    for (member, values) in once {
        lines.push(format!("{member} = {};", run.written(values[0], &homes)));
        let value = run.value(values[0]);
        if !homes.iter().any(|h| h.0 == value) {
            homes.push((value, member.clone()));
        }
    }
    let mut updates = 0;
    for round in 0..many.iter().map(|m| m.1.len()).max()? {
        for (member, values) in &many {
            let Some(now) = values.get(round) else { continue };
            let def = run.temp(unwrapped(now)).unwrap_or(now);
            let step = (round > 0)
                .then(|| last_step(def))
                .flatten()
                .filter(|(left, _, _)| run.value(left) == run.value(values[round - 1]));
            match step {
                Some((_, op, right)) => {
                    lines.push(format!("{member} {op}= {};", run.written(right, &homes)));
                    updates += 1;
                }
                None => lines.push(format!("{member} = {};", run.written(now, &homes))),
            }
        }
    }
    if updates == 0 {
        return None;
    }
    // After the run a temporary is read from the member that ends with its value; one no member ends with is set
    // after the run's stores, from the members.
    let mut tail = inside[end..].to_string();
    let ends: Vec<(String, &str)> =
        run.members.iter().filter(|m| writes(&tail, &m.0) == 0).map(|m| (run.value(m.1.last().copied().unwrap_or("")), m.0.as_str())).collect();
    let mut kept: Vec<&str> = vec![];
    for (t, def) in &run.temps {
        if hits(&tail, t).is_empty() {
            continue;
        }
        match ends.iter().find(|e| e.0 == run.value(t)) {
            Some((_, member)) => tail = substituted(&tail, &|w| (w == *t).then(|| member.to_string())),
            None => {
                lines.push(format!("{t} = {};", run.written(def, &homes)));
                kept.push(*t);
            }
        }
    }
    let line_start = inside[..start].rfind('\n').map_or(0, |k| k + 1);
    let indent = &inside[line_start..start];
    let indent = if indent.trim().is_empty() { indent } else { "    " };
    // The declarations of the temporaries that are gone go with them.
    let mut before = String::new();
    for line in inside[..start].split_inclusive('\n') {
        let gone = declaration(line.trim()).is_some_and(|(_, n)| run.temp(n).is_some() && !kept.contains(&n));
        if !gone {
            before.push_str(line);
        }
    }
    Some(format!("{{{before}{}{tail}}}", lines.join(&format!("\n{indent}"))))
}

/// One child: the function's first run of chained member stores as copies and compound updates.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let head: String = header.iter().collect();
    let Some((brace, end)) = definition(&src, &fname) else { return vec![] };
    let types = format!("{head}\n{}", &src[..brace]);
    match rewritten(&src[brace..=end], &types) {
        Some(body) => vec![(cs(FAMILY), cs(&format!("{}{}{}", &src[..brace], body, &src[end + 1..])))],
        None => vec![],
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_store_chains_as_updates.variants" => {
            let h = text(a.get(2).copied().unwrap_or(""));
            let v = variants(&text(a[0]), &text(a[1]), &h);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("in_lane"), &cs("")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "typedef struct { f64 x; f64 y; } Vec2;\n\ns32 in_lane(Obj *o) {\n    Vec2 p;\n    Vec2 pos;\n    Vec2 dir;\n    f64 t0;\n    f64 t1;\n    f64 t2;\n    f64 t3;\n    f64 d0;\n    f64 d1;\n    f64 u;\n\n    d0 = o->dx;\n    dir.x = d0;\n    d1 = o->dy;\n    dir.y = d1;\n    t0 = o->x;\n    pos.x = t0;\n    t1 = o->y - D_100;\n    t2 = t1 + (d1 * D_200);\n    pos.y = t1;\n    p.y = t1;\n    p.x = t0;\n    p.y = t2;\n    t3 = t2 - D_300;\n    p.x = t0 + (d0 * D_200);\n    p.y = t3;\n    u = t0 * 2.0;\n    if (t3 > 0.0) {\n        return 0;\n    }\n    return u < d1;\n}\n";

    #[test]
    fn a_chain_of_stores_becomes_a_copy_and_compound_updates() {
        let t = texts(SRC);
        assert_eq!(t.len(), 1, "{t:?}");
        let want = "    Vec2 p;\n    Vec2 pos;\n    Vec2 dir;\n    f64 u;\n\n    dir.x = o->dx;\n    dir.y = o->dy;\n    pos.x = o->x;\n    pos.y = o->y - D_100;\n    p.x = pos.x;\n    p.y = pos.y;\n    p.x += dir.x * D_200;\n    p.y += dir.y * D_200;\n    p.y -= D_300;\n    u = pos.x * 2.0;\n    if (p.y > 0.0) {\n        return 0;\n    }\n    return u < dir.y;\n}\n";
        assert!(t[0].ends_with(want), "{}", t[0]);
        // The child has no chain left.
        assert!(texts(&t[0]).is_empty());
    }

    #[test]
    fn a_temporary_no_member_ends_with_is_set_after_the_stores() {
        let src = SRC.replace("    if (t3 > 0.0) {", "    if (t2 > 0.0) {");
        let t = texts(&src);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].contains("    f64 t2;\n") && !t[0].contains("    f64 t3;\n"), "{}", t[0]);
        assert!(t[0].contains("    p.y -= D_300;\n    t2 = pos.y + (dir.y * D_200);\n    u = pos.x * 2.0;\n    if (t2 > 0.0) {"), "{}", t[0]);
    }

    #[test]
    fn declines_a_run_whose_order_is_not_free_or_that_has_no_chain() {
        // A call in the run.
        assert!(texts(&SRC.replace("d1 = o->dy;", "d1 = length(o);")).is_empty());
        // The run reads a record it fills.
        assert!(texts(&SRC.replace("t3 = t2 - D_300;", "t3 = p.y - D_300;")).is_empty());
        // A record's address is taken.
        assert!(texts(&SRC.replace("    return u < d1;", "    use(&p);\n    return u < d1;")).is_empty());
        // A temporary is set again later.
        assert!(texts(&SRC.replace("    return u < d1;", "    d1 = 0.0;\n    return u < d1;")).is_empty());
        // Every member is stored once: nothing to chain.
        assert!(texts("typedef struct { f64 x; f64 y; } Vec2;\n\nvoid in_lane(Obj *o) {\n    Vec2 p;\n    f64 t0;\n\n    t0 = o->x;\n    p.x = t0;\n    p.y = t0 + 1.0;\n    o->x = t0;\n}\n").is_empty());
        // Stored twice, but the second value is not the first plus something.
        assert!(texts("typedef struct { f64 x; f64 y; } Vec2;\n\nvoid in_lane(Obj *o) {\n    Vec2 p;\n    f64 t0;\n\n    t0 = o->x;\n    p.x = t0;\n    p.x = o->y;\n    o->x = t0;\n}\n").is_empty());
    }
}
