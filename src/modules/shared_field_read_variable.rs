//! Rust-only repair: a field read (`p->f`) that several call statements in nested blocks pass as an argument, read
//! once into one function-scope variable at each statement instead (`v = p->f; call(v << 5, ...)`); and a block local
//! loaded from that field (`s32 y; ... y = p->f;`) replaced by the same variable.
//!
//! GCC 2.7.2's `global.c` moves preferences between pseudos. `set_preference` strips one rtx level, so a load
//! `(set local (mem (reg giv)))` gives the pointer giv a preference for the local's hard register. Then
//! `expand_preferences` merges the giv's preferences into any global that dies in the giv's init
//! (`giv = list + 8`), and that global takes the lowest preferred free register. Each block that loads the field into a
//! block-local pseudo (one local-alloc puts in `$a1`, the second argument) therefore pulls the list pointer toward
//! `$a1`. A pseudo that lives in several blocks is global and records no such preference.
//!
//! Case: a 587-instruction N64 pickup-scan loop (SN64 GCC 2.7.2 build 0001, `-O2`) at 40. Its only rows were the entry's
//! list header in `$a1` and the player pointer in `$a2`, where the target has `$t1` and `$a1`. Reading `obj->y` (and
//! `obj->x`) through one function-scope variable in the three call blocks that pass it made the entry and two of those
//! blocks exact. The third block, a random-offset spawn, then needed a different statement shape that is still open
//! (docs/learnings/experiment/shared-field-variable-fixes-entry-but-breaks-sched1-boost-block.md in decompdecomp).
//!
//! One child per field expression read at two or more sites (call arguments and whole-right-hand-side loads into a
//! block local), plus one child that does every such field at once.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_field_read_variable",
    families: &["shared_field_read_variable"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_field_read_variable";
const LIMIT: usize = 48;
const SUBSET_MAX: usize = 5;
const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "do", "else", "case", "goto", "sizeof"];

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifier ending just before `i` (spaces skipped), as `(start, end)`.
fn ident_before(t: &[char], mut i: usize) -> Option<(usize, usize)> {
    while i > 0 && t[i - 1] == ' ' {
        i -= 1;
    }
    let end = i;
    while i > 0 && ident_char(t[i - 1]) {
        i -= 1;
    }
    (i < end && !t[i].is_ascii_digit()).then_some((i, end))
}

/// The identifier starting at `i` (spaces skipped), as `(start, end)`.
fn ident_after(t: &[char], mut i: usize, stop: usize) -> Option<(usize, usize)> {
    while i < stop && t[i] == ' ' {
        i += 1;
    }
    let start = i;
    while i < stop && ident_char(t[i]) {
        i += 1;
    }
    (start < i && !t[start].is_ascii_digit()).then_some((start, i))
}

fn next_char(t: &[char], mut i: usize, stop: usize) -> Option<(usize, char)> {
    while i < stop && t[i].is_whitespace() {
        i += 1;
    }
    (i < stop).then(|| (i, t[i]))
}

fn prev_char(t: &[char], mut i: usize, floor: usize) -> Option<(usize, char)> {
    while i > floor && t[i - 1].is_whitespace() {
        i -= 1;
    }
    (i > floor).then(|| (i - 1, t[i - 1]))
}

/// Whether `word` occurs in `t[a..b]` as a whole identifier.
fn mentions(t: &[char], a: usize, b: usize, word: &[char]) -> bool {
    let n = word.len();
    (a..b.saturating_sub(n - 1)).any(|i| {
        t[i..i + n] == *word && (i == 0 || !ident_char(t[i - 1])) && t.get(i + n).is_none_or(|c| !ident_char(*c))
    })
}

/// Every whole-identifier occurrence of `word` in `t[a..b]` that is not a member name (`->word`, `.word`).
fn uses(t: &[char], a: usize, b: usize, word: &[char]) -> Vec<usize> {
    let n = word.len();
    (a..b.saturating_sub(n - 1))
        .filter(|&i| {
            t[i..i + n] == *word
                && (i == 0 || !ident_char(t[i - 1]))
                && t.get(i + n).is_none_or(|c| !ident_char(*c))
                && !matches!(prev_char(t, i, a), Some((_, '.')) | Some((_, '>')))
        })
        .collect()
}

/// One read of `base->field` and the statement that holds it.
struct Site {
    key: String,
    field: String,
    /// The read's span.
    span: (usize, usize),
    /// Where the statement's first character is, and its indentation.
    stmt: usize,
    indent: Text,
    /// A block local loaded by this read (`local = p->f;` or `T local = p->f;`): its name and block.
    local: Option<(Text, usize, usize, usize)>,
}

/// Whether `at` sits inside the argument list of a call (`name(...)`) that opens after `first`; a read inside only casts
/// and grouping parentheses (`dx = ((s32)(px - p->x)) >> 3`) is not one.
fn in_call(clean: &[char], first: usize, at: usize) -> bool {
    let mut depth = 0i64;
    for k in (first..at).rev() {
        match clean[k] {
            ')' => depth += 1,
            '(' if depth > 0 => depth -= 1,
            '(' => {
                if let Some((a, b)) = ident_before(clean, k) {
                    if !KEYWORDS.contains(&s(&clean[a..b]).as_str()) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// The brace depth inside the body at each position (0 = the function's top level).
fn depths(clean: &[char], open: usize, end: usize) -> Vec<i64> {
    let mut out = vec![-1i64; clean.len()];
    let mut depth = 0i64;
    for (i, slot) in out.iter_mut().enumerate().take(end.saturating_sub(1)).skip(open + 1) {
        *slot = depth;
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    out
}

/// The `{` that opens the block holding `at` and the `}` that closes it.
fn block_of(clean: &[char], at: usize, floor: usize, stop: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut i = at;
    let open = loop {
        if i <= floor {
            return None;
        }
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => break i,
            '{' => depth -= 1,
            _ => {}
        }
    };
    let mut depth = 0i64;
    for (k, c) in clean.iter().enumerate().take(stop).skip(open + 1) {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some((open, k)),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Where the declaration `TYPE name;` of a block local sits in `clean[open..close]`: `(start, end)` of the whole line's
/// statement, only when it declares nothing else and has no initializer, or `(start of TYPE, start of name)` for one
/// with an initializer.
fn local_decl(clean: &[char], open: usize, close: usize, name: &[char]) -> Option<(usize, usize, bool)> {
    for at in uses(clean, open, close, name) {
        let Some((_, tend)) = ident_before(clean, at) else { continue };
        let Some((tstart, _)) = ident_before(clean, tend) else { continue };
        let ty = s(&clean[tstart..tend]);
        if !["s8", "u8", "s16", "u16", "s32", "u32", "int", "short", "char", "long"].contains(&ty.as_str()) {
            continue;
        }
        if let Some((k, _)) = prev_char(clean, tstart, open).filter(|(_, c)| matches!(c, ';' | '{' | '}')) {
            let after = next_char(clean, at + name.len(), close);
            return match after {
                Some((e, ';')) => Some((tstart, e + 1, false)),
                Some((_, '=')) => Some((tstart, at, true)),
                _ => None,
            };
        }
    }
    None
}

fn sites(clean: &[char], open: usize, end: usize) -> Vec<Site> {
    let depth = depths(clean, open, end);
    let mut out = vec![];
    let mut i = open + 1;
    let stop = end.saturating_sub(1);
    while i + 1 < stop {
        if !(clean[i] == '-' && clean[i + 1] == '>') {
            i += 1;
            continue;
        }
        let arrow = i;
        i += 2;
        let (Some(base), Some(field)) = (ident_before(clean, arrow), ident_after(clean, arrow + 2, stop)) else { continue };
        if depth[base.0] < 1 {
            continue;
        }
        // A read: not called, indexed, a deeper member, written, incremented, or the object of `&`/`*`/`.`/`->`.
        let after = next_char(clean, field.1, stop);
        let written = match after {
            Some((k, '=')) => clean.get(k + 1) != Some(&'='),
            Some((k, c)) if "+-*/|&^<>%".contains(c) => {
                let next = clean.get(k + 1).copied();
                next == Some(c) && matches!(c, '+' | '-')
                    || next == Some('=')
                    || (matches!(c, '<' | '>') && next == Some(c) && clean.get(k + 2) == Some(&'='))
                    || (c == '-' && next == Some('>'))
            }
            Some((_, '(')) | Some((_, '[')) | Some((_, '.')) => true,
            _ => false,
        };
        let before = prev_char(clean, base.0, open);
        // `&p->f`, `a.p->f`, `q->p->f`, `++p->f` and a prefix `*p->f` are not plain reads of the field; `a * p->f` is.
        let unary_star = match before {
            Some((k, '*')) => match prev_char(clean, k, open) {
                Some((_, c)) => !(ident_char(c) || c == ')' || c == ']'),
                None => true,
            },
            _ => false,
        };
        let incremented = match before {
            Some((k, c @ ('+' | '-'))) => k > 0 && clean[k - 1] == c,
            _ => false,
        };
        if written || unary_star || incremented || matches!(before, Some((_, '&' | '.' | '>'))) {
            continue;
        }
        // The statement: back to the previous `;`, `{` or `}`, which must begin its own line.
        let Some(sb) = (open..base.0).rev().find(|&k| matches!(clean[k], ';' | '{' | '}')) else { continue };
        let Some((first, _)) = next_char(clean, sb + 1, base.0 + 1) else { continue };
        let line = (open..first).rev().find(|&k| clean[k] == '\n').map_or(open + 1, |k| k + 1);
        if line <= sb || clean[line..first].iter().any(|c| !matches!(c, ' ' | '\t')) {
            continue;
        }
        let head = ident_after(clean, first, stop).map(|(a, b)| s(&clean[a..b])).unwrap_or_default();
        if KEYWORDS.contains(&head.as_str()) {
            continue;
        }
        let paren = clean[first..base.0].iter().fold(0i64, |d, c| d + (*c == '(') as i64 - (*c == ')') as i64);
        // A declaration (`s32 r = g(p->f);`) can't have a statement put before it.
        if paren > 0 && first_statement(clean, first - 1, stop) != Some(first) {
            continue;
        }
        let Some(se) = (field.1..stop).find(|&k| clean[k] == ';') else { continue };
        if clean[first..se].contains(&'{') {
            continue;
        }
        let base_name = &clean[base.0..base.1];
        // The base must not change in the statement (`obj = obj->next` reads before it writes).
        let base_written = uses(clean, first, se, base_name).iter().any(|&u| {
            let n = next_char(clean, u + base_name.len(), se);
            matches!(n, Some((k, '=')) if clean.get(k + 1) != Some(&'='))
                || matches!(n, Some((k, c)) if (c == '+' || c == '-') && clean.get(k + 1) == Some(&c))
        });
        if base_written {
            continue;
        }
        let key = format!("{}->{}", s(base_name), s(&clean[field.0..field.1]));
        let mut local = None;
        if paren == 0 {
            // `local = p->f;` / `T local = p->f;` with nothing else on the right.
            let Some((eq, '=')) = prev_char(clean, base.0, first) else { continue };
            if next_char(clean, field.1, stop).map(|x| x.0) != Some(se) {
                continue;
            }
            let Some(name) = ident_before(clean, eq) else { continue };
            let name_t = clean[name.0..name.1].to_vec();
            let Some((bopen, bclose)) = block_of(clean, first, open, stop) else { continue };
            let Some((ds, de, init)) = local_decl(clean, bopen, bclose, &name_t) else { continue };
            // Loaded once: every other mention reads it.
            let writes = uses(clean, bopen, bclose, &name_t).iter().filter(|&&u| {
                let n = next_char(clean, u + name_t.len(), bclose);
                u != name.0 && (matches!(n, Some((k, '=')) if clean.get(k + 1) != Some(&'=')) || matches!(n, Some((_, '['))))
                    || matches!(prev_char(clean, u, bopen), Some((_, '&')))
            }).count();
            if writes > 0 || (init && ds > name.0) || (!init && de > first) {
                continue;
            }
            local = Some((name_t, bopen, bclose, if init { ds } else { usize::MAX }));
        } else if paren < 1 || !in_call(clean, first, base.0) {
            continue;
        }
        let indent = clean[line..first].to_vec();
        out.push(Site { key, field: s(&clean[field.0..field.1]), span: (base.0, field.1), stmt: first, indent, local });
    }
    out
}

fn fresh(source: &[char], field: &str) -> String {
    let mut name = format!("fr_{field}");
    let mut n = 2;
    while mentions(source, 0, source.len(), &cs(&name)) {
        name = format!("fr_{field}_{n}");
        n += 1;
    }
    name
}

/// The first character of the first statement in the block `clean[open..close]` that is not a declaration
/// (`TYPE name ...;`, `TYPE *name ...;`, `struct T name;`).
fn first_statement(clean: &[char], open: usize, close: usize) -> Option<usize> {
    let mut at = open + 1;
    loop {
        let (first, _) = next_char(clean, at, close)?;
        let Some(word) = ident_after(clean, first, close) else { return Some(first) };
        let head = s(&clean[word.0..word.1]);
        let mut k = word.1;
        if matches!(head.as_str(), "struct" | "union" | "enum" | "unsigned" | "signed" | "const" | "volatile" | "static" | "register") {
            match ident_after(clean, k, close) {
                Some(w) => k = w.1,
                None => return Some(first),
            }
        } else if KEYWORDS.contains(&head.as_str()) {
            return Some(first);
        }
        let Some((n, c)) = next_char(clean, k, close) else { return Some(first) };
        let declares = c == '*' || (ident_char(c) && ident_after(clean, n, close).is_some());
        if !declares {
            return Some(first);
        }
        at = (k..close).find(|&j| clean[j] == ';')? + 1;
    }
}

/// The edits for one shared variable over `group`.
fn group_edits(source: &[char], clean: &[char], group: &[&Site], var: &str) -> Option<Vec<Edit>> {
    let v = cs(var);
    let mut edits: Vec<Edit> = vec![];
    for site in group {
        match &site.local {
            None => {
                let line = format!("{var} = {};\n{}", s(&source[site.span.0..site.span.1]), s(&site.indent));
                edits.push((site.stmt, site.stmt, cs(&line)));
                edits.push((site.span.0, site.span.1, v.clone()));
            }
            Some((name, bopen, bclose, init_type)) => {
                for u in uses(clean, *bopen, *bclose, name) {
                    edits.push((u, u + name.len(), v.clone()));
                }
                if *init_type != usize::MAX {
                    // `T local = p->f;` goes, and `fr = p->f;` opens the block's statements: GCC 2.7.2's C takes no
                    // statement before a declaration, so the load cannot stay where the declaration was.
                    let semi = (*init_type..*bclose).find(|&k| clean[k] == ';')?;
                    edits.retain(|e| !(e.0 >= *init_type && e.0 < semi));
                    let mut start = *init_type;
                    while start > 0 && matches!(source[start - 1], ' ' | '\t') {
                        start -= 1;
                    }
                    let end = if source.get(semi + 1) == Some(&'\n') { semi + 2 } else { semi + 1 };
                    edits.push((start, end, vec![]));
                    let first = first_statement(clean, *bopen, *bclose)?;
                    if first < end {
                        return None;
                    }
                    let line = format!("{var} = {};\n{}", s(&source[site.span.0..site.span.1]), s(&site.indent));
                    edits.push((first, first, cs(&line)));
                } else {
                    let (ds, de, _) = local_decl(clean, *bopen, *bclose, name)?;
                    edits.retain(|e| !(e.0 >= ds && e.0 < de));
                    let mut start = ds;
                    while start > 0 && matches!(source[start - 1], ' ' | '\t') {
                        start -= 1;
                    }
                    let end = if source.get(de) == Some(&'\n') { de + 1 } else { de };
                    edits.push((start, end, vec![]));
                }
            }
        }
    }
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let all = sites(clean, part.opening, part.end);
    let mut keys: Vec<String> = vec![];
    for site in &all {
        if !keys.contains(&site.key) {
            keys.push(site.key.clone());
        }
    }
    let mut groups: Vec<(String, Vec<&Site>)> = vec![];
    for key in keys {
        let group: Vec<&Site> = all.iter().filter(|x| x.key == key).collect();
        let statements = {
            let mut st: Vec<usize> = group.iter().map(|x| x.stmt).collect();
            st.dedup();
            st.len()
        };
        // Worth it only when a call argument is among the reads and two statements share it.
        if statements >= 2 && group.iter().any(|x| x.local.is_none()) {
            groups.push((key, group));
        }
    }
    let top = part.opening + 1;
    let mut out: Vec<(Text, Text)> = vec![];
    let mut every: Vec<Edit> = vec![];
    let mut names: Vec<String> = vec![];
    let mut later: Vec<(Vec<&Site>, String)> = vec![];
    for (_, group) in &groups {
        let mut var = fresh(source, &group[0].field);
        while names.contains(&var) {
            var.push('_');
        }
        let Some(edits) = site_edits(source, clean, group, &var) else { continue };
        let decl = (top, top, cs(&format!("\n    s32 {var};")));
        let mut one = edits.clone();
        one.push(decl.clone());
        push(&mut out, source, &one);
        every.extend(edits);
        every.push(decl);
        later.push((group.clone(), var.clone()));
        names.push(var);
    }
    if names.len() >= 2 {
        push(&mut out, source, &every);
    }
    // Which blocks must share the variable is the judge's call: in the case above, sharing it in every block that
    // reads the field scored worse than the saved best, and three of its five blocks were the target. So every subset
    // of two or more statements (largest first), for a field read in at most `SUBSET_MAX` statements.
    for (group, var) in later {
        let mut stmts: Vec<usize> = group.iter().map(|x| x.stmt).collect();
        stmts.dedup();
        let n = stmts.len();
        if !(3..=SUBSET_MAX).contains(&n) {
            continue;
        }
        let mut masks: Vec<u32> = (1u32..(1 << n) - 1).filter(|m| m.count_ones() >= 2).collect();
        masks.sort_by_key(|m| std::cmp::Reverse(m.count_ones()));
        for mask in masks {
            let picked: Vec<&Site> = group.iter().copied().filter(|x| {
                let k = stmts.iter().position(|&st| st == x.stmt).unwrap();
                mask & (1 << k) != 0
            }).collect();
            if picked.iter().all(|x| x.local.is_some()) {
                continue;
            }
            let Some(mut edits) = site_edits(source, clean, &picked, &var) else { continue };
            edits.push((top, top, cs(&format!("\n    s32 {var};"))));
            push(&mut out, source, &edits);
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

/// The edits that read `group`'s field through `var`: one load per statement.
fn site_edits(source: &[char], clean: &[char], group: &[&Site], var: &str) -> Option<Vec<Edit>> {
    let mut seen: Vec<usize> = vec![];
    let firsts: Vec<&Site> = group.iter().copied().filter(|x| x.local.is_some() || !seen.contains(&x.stmt) && { seen.push(x.stmt); true }).collect();
    let mut edits = group_edits(source, clean, &firsts, var)?;
    for x in group.iter().filter(|x| x.local.is_none() && !firsts.iter().any(|f| std::ptr::eq(*f, **x))) {
        edits.push((x.span.0, x.span.1, cs(var)));
    }
    Some(edits)
}

fn push(out: &mut Vec<(Text, Text)>, source: &[char], edits: &[Edit]) {
    let child = edit(source, edits);
    if child != source && out.len() < LIMIT && !out.iter().any(|(_, c)| *c == child) {
        out.push((cs(FAMILY), child));
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_field_read_variable.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(Obj *list) {\n    Obj *obj;\n    for (obj = list; obj; obj = obj->next) {\n        {\n            d = ((s32)(px - obj->x)) >> 3;\n        }\n        if (obj->kind == 1) {\n            s32 x = obj->x;\n            s32 y;\n            u8 r = *rng;\n            y = obj->y;\n            spawn(x << 5, (y << 5) + r, 1);\n        } else if (obj->kind == 2) {\n            spawn(obj->x << 5, obj->y << 5, 2);\n        } else {\n            puff(obj->x << 5, obj->y << 5);\n        }\n    }\n}\n";

    #[test]
    fn shares_a_field_read_across_call_blocks() {
        let res = variants(&cs(SRC), &cs("f"));
        // x, y, both, then the three two-block subsets of x and of y.
        assert_eq!(res.len(), 9, "{res:?}");
        let pair = s(&res[3].1);
        assert!(pair.contains("            spawn(fr_x << 5, obj->y << 5, 2);") && pair.contains("            puff(obj->x << 5, obj->y << 5);"), "{pair}");
        let y = s(&res[1].1);
        assert!(y.starts_with("void f(Obj *list) {\n    s32 fr_y;\n    Obj *obj;"), "{y}");
        // The block local becomes the shared variable, and its declaration goes.
        assert!(y.contains("            u8 r = *rng;\n            fr_y = obj->y;\n            spawn(x << 5, (fr_y << 5) + r, 1);"), "{y}");
        assert!(!y.contains("s32 y;"), "{y}");
        assert!(y.contains("            s32 x = obj->x;\n            u8 r = *rng;"), "{y}");
        assert!(y.contains("d = ((s32)(px - obj->x)) >> 3;"), "{y}");
        assert!(y.contains("            fr_y = obj->y;\n            spawn(obj->x << 5, fr_y << 5, 2);"), "{y}");
        assert!(y.contains("            fr_y = obj->y;\n            puff(obj->x << 5, fr_y << 5);"), "{y}");
        let x = s(&res[0].1);
        assert!(x.contains("            s32 y;\n            u8 r = *rng;\n            fr_x = obj->x;\n            y = obj->y;"), "{x}");
        assert!(x.contains("fr_x = obj->x;\n            spawn(fr_x << 5, obj->y << 5, 2);"), "{x}");
        let both = s(&res[2].1);
        assert!(both.contains("    s32 fr_x;") && both.contains("    s32 fr_y;"), "{both}");
        assert!(both.contains("            fr_x = obj->x;\n            fr_y = obj->y;\n            puff(fr_x << 5, fr_y << 5);"), "{both}");
    }

    #[test]
    fn leaves_a_single_site_writes_and_top_level_reads() {
        let once = "void f(Obj *o) {\n    if (a) {\n        g(o->x);\n    }\n}\n";
        assert!(variants(&cs(once), &cs("f")).is_empty());
        let written = "void f(Obj *o) {\n    if (a) {\n        o->x = g(1);\n    } else {\n        o->x += 2;\n    }\n}\n";
        assert!(variants(&cs(written), &cs("f")).is_empty());
        let top = "void f(Obj *o) {\n    g(o->x);\n    h(o->x);\n}\n";
        assert!(variants(&cs(top), &cs("f")).is_empty());
        let decl = "void f(Obj *o) {\n    if (a) {\n        s32 r = g(o->x);\n    } else {\n        s32 q = h(o->x);\n    }\n}\n";
        assert!(variants(&cs(decl), &cs("f")).is_empty());
        let moved = "void f(Obj *o) {\n    if (a) {\n        o = g(o->x);\n    } else {\n        o = h(o->x);\n    }\n}\n";
        assert!(variants(&cs(moved), &cs("f")).is_empty());
    }
}
