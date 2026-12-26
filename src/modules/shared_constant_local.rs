//! One constant that several member stores of a function use, held in a local above them all, and a local that is done taking up
//! the result it was used for.
//!
//! ```text
//! s->flags &= ~8;  ..  t->flags &= ~8;   ->   held_ = 0xF7;  s->flags &= held_;  ..  t->flags &= held_;
//! t->flags &= held_;                     ->   held_ &= t->flags;  t->flags = held_;       (held_ is not read again)
//! ```
//!
//! Why (GCC 2.9 for Thumb): written out, each constant is a temporary of its own block, which local-alloc gives the first free
//! register. Held across two blocks it is placed after them by global-alloc, and the second step then takes the held register over
//! instead of copying it: the target has one `movs` for both and `ands r2, r1` where the copy would show.
//!
//! `constant_store_local` shares the constants of plain stores inside one block; here the stores may stand in different blocks of
//! the function or of its own static helpers, and compound ones count.
//!
//! No JSON rule: the place above all the uses comes from the blocks, and the second step needs to know that the local is dead.
use super::integer_repair_support::{edit, integer, IDENT};
use super::never_true_arm::owners;
use super::pattern_repairs::{re, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "shared_constant_local";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_constant_local",
    families: &["shared_constant_local"],
    needs: &["source", "name"],
    order: 191,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// `place = K;`, `place &= K;`: the statement, the place and operator, and the constant's span.
struct Use {
    from: usize,
    constant: (usize, usize),
    operator: Option<char>,
}

fn uses(l: &Locals) -> Vec<Use> {
    let clean = &l.part.clean;
    let whole = re(&format!(r"(\(*(?:\([^()]*\)\s*)*\*?\s*\(*{IDENT}[^=;{{}}!<>]*?(?:->|\.|\[|\*)[^=;{{}}!<>&|^+-]*?)\s*([&|^])?=(?!=)\s*(\(*\s*~?\s*(?:0[xX][0-9a-fA-F]+|\d+)[uU]?\s*\)*)\s*;\Z"));
    l.steps
        .iter()
        .filter_map(|s| {
            let m = whole.match_at(&clean[..s.span.1], s.span.0)?;
            Some(Use { from: s.span.0, constant: (m[6]?, m[7]?), operator: m[4].map(|k| clean[k]) })
        })
        .collect()
}

/// The value of `K`, `~K`, in any brackets.
fn value(text: &[char]) -> Option<i128> {
    let plain: Text = text.iter().copied().filter(|c| !py_isspace(*c) && !matches!(c, '(' | ')' | 'u' | 'U')).collect();
    match plain.split_first() {
        Some(('~', rest)) => integer(rest).map(|v| !v),
        _ => integer(&plain),
    }
}

/// The braces open at `at`.
fn blocks(clean: &[char], from: usize, at: usize) -> Vec<usize> {
    let mut open = vec![];
    for k in from..at {
        match clean[k] {
            '{' => open.push(k),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open
}

/// The start of the statement that holds `first`, in the innermost block that holds `last` too.
fn above(clean: &[char], opening: usize, first: usize, last: usize) -> usize {
    let (a, b) = (blocks(clean, opening, first), blocks(clean, opening, last));
    let open = a.iter().zip(&b).take_while(|(x, y)| x == y).last().map_or(opening, |(x, _)| *x);
    let follows = re(r"\s*(?:else|while)\b");
    let (mut depth, mut start, mut fresh) = (0i32, first, true);
    for k in open + 1..=first {
        if fresh && depth == 0 && !py_isspace(clean[k]) {
            (start, fresh) = (k, false);
        }
        match clean[k] {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && matches!(clean[k], ';' | '}') && follows.match_at(clean, k + 1).is_none() {
            fresh = true;
        }
    }
    start
}

/// Whether every brace that is open at `first` and closed before `last` is a block on its own, not the arm of a test or a loop's body.
fn plain_blocks(clean: &[char], opening: usize, first: usize, last: usize) -> bool {
    let around = blocks(clean, opening, last);
    let starts = |at: usize| matches!((0..at).rev().find(|&k| !py_isspace(clean[k])).map(|k| clean[k]), Some(';' | '{' | '}'));
    starts(first) && blocks(clean, opening, first).into_iter().filter(|b| !around.contains(b)).all(starts)
}

/// The statement before the one at `at`, when it is a simple one of the same block.
fn ahead(clean: &[char], opening: usize, at: usize) -> Option<usize> {
    let end = (opening + 1..at).rev().find(|&k| !py_isspace(clean[k]))?;
    if clean[end] != ';' {
        return None;
    }
    let from = (opening..end).rev().find(|&k| matches!(clean[k], ';' | '{' | '}'))? + 1;
    let from = (from..end).find(|&k| !py_isspace(clean[k]))?;
    re(r"(?:if|else|for|while|do|switch|return)\b").match_at(clean, from).is_none().then_some(from)
}

fn held(source: &[char], l: &Locals, out: &mut Vec<Text>) {
    let clean = &l.part.clean;
    let mut all = uses(l);
    all.sort_by_key(|u| u.from);
    let mut done: Vec<i128> = vec![];
    for u in &all {
        let Some(v) = value(&clean[u.constant.0..u.constant.1]) else { continue };
        if done.contains(&v) {
            continue;
        }
        done.push(v);
        let mine: Vec<&Use> = all.iter().filter(|o| value(&clean[o.constant.0..o.constant.1]) == Some(v)).collect();
        if mine.len() < 2 {
            continue;
        }
        let (first, last) = (mine.iter().map(|o| o.from).min().unwrap(), mine.iter().map(|o| o.from).max().unwrap());
        // before the use itself or the statement ahead of it, when only plain blocks stand between: then on every way too
        let mut places = vec![];
        if plain_blocks(clean, l.part.opening, first, last) {
            places.push(first);
            places.extend(ahead(clean, l.part.opening, first));
        }
        places.push(above(clean, l.part.opening, first, last));
        places.dedup();
        // a declaration after it in the block would no longer come first
        let inside = |at: usize| blocks(clean, l.part.opening, at);
        places.retain(|&at| !l.vars.iter().any(|v| !v.param && v.statement.0 >= at && inside(v.statement.0) == inside(at)));
        let name = (0..).map(|n| if n == 0 { "held_".to_string() } else { format!("held{n}_") }).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
        let written: String = clean[u.constant.0..u.constant.1].iter().collect();
        let mut spelled = vec![written.trim().to_string()];
        // a mask with every high bit set: the byte or halfword of it, when nothing but `&=` uses it
        if v < 0 && mine.iter().all(|o| o.operator == Some('&')) {
            spelled = if v >= -256 { vec![format!("0x{:X}", v & 0xFF), format!("0x{:X}", v & 0xFFFF)] } else { vec![format!("0x{:X}", v & 0xFFFF)] };
            spelled.push(written.trim().to_string());
        }
        for (n, k) in spelled.iter().enumerate() {
            // cut to a byte, a wider member would lose bits
            if n + 1 < spelled.len() && !mine.iter().all(|o| width(l, o).is_some_and(|w| w == if k.len() == 4 { 1 } else { 2 })) {
                continue;
            }
            for &at in &places {
                let mut edits: Vec<Edit> = vec![(l.part.opening + 1, l.part.opening + 1, cs(&format!(" u32 {name};"))), (at, at, cs(&format!("{name} = {k}; ")))];
                edits.extend(mine.iter().map(|o| (o.constant.0, o.constant.1, cs(&name))));
                out.push(edit(source, &edits));
            }
        }
    }
}

/// The size of the member a use stores to, when every record of the file that has a member of that name agrees.
fn width(l: &Locals, u: &Use) -> Option<usize> {
    let clean = &l.part.clean;
    let m = re(&format!(r"(?:->|\.)\s*({IDENT})\s*(?:\[[^\]]*\]\s*)?[&|^]?=")).search(&clean[..u.constant.0], u.from)?;
    let name: String = clean[m[2]?..m[3]?].iter().collect();
    let mut sizes: Vec<usize> = re(&format!(r"(?<=[;{{])\s*(?:volatile\s+)?({IDENT})\s+(?:{IDENT}\s*,\s*)*{name}\s*(?:\[[^\]]*\]\s*)?[;,]"))
        .find_all(clean)
        .iter()
        .map(|m| match clean[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().as_str() {
            "u8" => 1,
            "u16" => 2,
            _ => 0,
        })
        .collect();
    sizes.sort();
    sizes.dedup();
    (sizes.len() == 1 && sizes[0] > 0).then(|| sizes[0])
}

/// `place &= v;` with `v` not read again: `v &= place; place = v;`.
fn taken_over(source: &[char], l: &Locals, out: &mut Vec<Text>) {
    let clean = &l.part.clean;
    let whole = re(&format!(r"([^=;{{}}]+?)\s*([&|^+])=\s*({IDENT})\s*;\Z"));
    for s in &l.steps {
        let Some(m) = whole.match_at(&clean[..s.span.1], s.span.0) else { continue };
        let part = |a: Option<usize>, b: Option<usize>| clean[a.unwrap()..b.unwrap()].iter().collect::<String>();
        let (place, sign, me) = (part(m[2], m[3]), part(m[4], m[5]), part(m[6], m[7]));
        let Some(k) = l.known(&cs(&me), s.span.0) else { continue };
        let v = &l.vars[k];
        if v.pinned || v.stars > 0 || v.bytes() != Some(4) || s.live_out.contains(&k) || !re(r"->|\.|\[|\*").search(&cs(&place), 0).is_some() || re(&format!(r"\b{me}\b|\+\+|--|\w\s*\(")).search(&cs(&place), 0).is_some() {
            continue;
        }
        let before = (0..s.span.0).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
        let text = format!("{me} {sign}= {place}; {place} = {me};");
        out.push(edit(source, &[(s.span.0, s.span.1, cs(&if matches!(before, ';' | '{' | '}') { text } else { format!("{{ {text} }}") }))]));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<Text> = vec![];
    for owner in owners(source, name) {
        let Some(l) = read(source, &owner) else { continue };
        // a place above the uses is above them on every way there
        if re(r"\b(?:goto|case|default)\b").search(l.part.body(), 0).is_none() {
            held(source, &l, &mut out);
        }
        taken_over(source, &l, &mut out);
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_constant_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    const RECORD: &str = "typedef struct { u8 a; u8 b; u8 flags; u16 w; } S;\n";

    #[test]
    fn stores_in_two_blocks_share_one_constant() {
        let out = all(&format!("{RECORD}void f(S *s, S *t) {{\n    g();\n    {{ s->a = 0; s->flags &= ~8; }}\n    h();\n    if (t) {{ t->b = 0; t->flags &= ~8; }}\n}}\n"));
        let first = ["{ held_ = 0; s->a = held_; s->flags &= ~8; }", "held_ = 0; { s->a = held_; s->flags &= ~8; }", "{ s->a = 0; held_ = 0xF7; s->flags &= held_; }", "{ held_ = 0xF7; s->a = 0; s->flags &= held_; }", "held_ = 0xF7; { s->a = 0; s->flags &= held_; }", "{ s->a = 0; held_ = ~8; s->flags"];
        for (k, want) in first.iter().enumerate() {
            assert!(out[k].contains(want) && out[k].contains(if k < 2 { "t->b = held_;" } else { "t->flags &= held_;" }), "{k} {}", out[k]);
        }
        assert_eq!(out.len(), 8);
    }

    #[test]
    fn the_constant_is_set_on_every_way_to_its_uses() {
        let out = all(&format!("{RECORD}void f(S *s, u32 n) {{\n    if (n) {{ s->a = 3; }} else {{ s->b = 3; }}\n    g(s);\n}}\n"));
        assert!(out[0].contains("{ u32 held_;\n    held_ = 3; if (n) { s->a = held_; } else { s->b = held_; }"), "{}", out[0]);
        assert!(all(&format!("{RECORD}void f(S *s, u32 n) {{\n    if (n) goto end;\n    s->a = 3;\nend:\n    s->b = 3;\n}}\n")).is_empty());
    }

    #[test]
    fn a_wider_member_keeps_its_high_bits() {
        let out = all(&format!("{RECORD}void f(S *s) {{\n    s->w &= ~8;\n    g(s);\n    s->w &= ~8;\n}}\n"));
        assert!(out[0].contains("held_ = 0xFFF7;") && out[1].contains("held_ = ~8;") && out.len() == 2, "{out:?}");
    }

    #[test]
    fn a_local_read_no_more_takes_the_result() {
        let out = all(&format!("{RECORD}void f(S *s, u32 m) {{\n    s->flags &= m;\n    g(s);\n    if (s->a) s->flags &= m;\n}}\n"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (s->a) { m &= s->flags; s->flags = m; }"), "{}", out[0]);
    }
}
