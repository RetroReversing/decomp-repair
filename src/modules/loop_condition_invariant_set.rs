//! loop_condition_invariant_set.py: a pure assignment just before a do-while loop moved into the loop condition.
//! Complete for every argument.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mirror_local_drop::{unseen_local, unseen_value};
use super::pattern_repairs::{close, close_paren, finditer, re, rstrip, Edit};
use super::wave3_m_util::{grp, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "loop_condition_invariant_set";
const LIMIT: usize = 6;
const KEYWORDS: [&str; 6] = ["sizeof", "if", "while", "for", "switch", "return"];

fn is_kw(t: &[char]) -> bool { KEYWORDS.iter().any(|k| cs(k) == t) }

/// `_assigned(text)`.
fn assigned(text: &[char]) -> BTreeSet<Text> {
    let rx = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\]\s*)*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*({IDENT})|({IDENT})\s*(?:\+\+|--)"));
    finditer(&rx, text, 0, text.len())
        .iter()
        .map(|m| (1..=3).find_map(|k| grp(text, m, k).filter(|g| !g.is_empty())).unwrap().to_vec())
        .collect()
}

/// `_names(text)`.
fn names(text: &[char]) -> BTreeSet<Text> {
    finditer(&re(IDENT), text, 0, text.len()).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_pure(expr)`.
fn pure(expr: &[char]) -> bool {
    if !assigned(expr).is_empty() || re(r"[?;{}]").search(expr, 0).is_some() || expr.len() > 80 { return false; }
    !finditer(&re(&format!(r"({IDENT})\s*\(")), expr, 0, expr.len()).iter().any(|m| !is_kw(grp(expr, m, 1).unwrap()))
}

/// Whether `region` may change memory: a call, or a write to anything but a local nothing points at.
fn writes_memory(part: &View, region: &[char]) -> bool {
    let called = finditer(&re(&format!(r"({IDENT})\s*\(")), region, 0, region.len()).iter().any(|m| !is_kw(grp(region, m, 1).unwrap()));
    let through = re(r"(?:(?:^|[;{}])\s*\*|->|\.|\])[^;{}=<>!]*?(?:[-+*/%&|^]|<<|>>)?=(?!=)").search(region, 0).is_some();
    called || through || assigned(region).iter().any(|n| !unseen_local(part, n))
}

/// `expr` with the addresses it takes as constants: `&name`, and an array the file declares, named without its index.
fn addresses_dropped(clean: &[char], expr: &[char]) -> Text {
    let mut rest = expr.to_vec();
    let found = |rest: &[char]| {
        let taken = re(&format!(r"(?:^|(?<=[(+\-=,]))\s*&\s*{IDENT}\b(?!\s*[\[.(]|\s*->)")).search(rest, 0).map(|m| (m[0].unwrap(), m[1].unwrap()));
        taken.or_else(|| {
            finditer(&re(IDENT), rest, 0, rest.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).find(|&(a, b)| {
                let n: String = rest[a..b].iter().collect();
                let indexed = rest[b..].iter().find(|c| !c.is_whitespace()) == Some(&'[');
                !indexed && re(&format!(r"\bextern\b[^;(){{}}=]*?\b{n}\s*\[")).search(clean, 0).is_some()
            })
        })
    };
    while let Some(m) = re(r"(?<![\w.>])(?:sizeof\s*\([^()]*\)|NULL\b)").search(&rest, 0) {
        rest.splice(m[0].unwrap()..m[1].unwrap(), ['0']);
    }
    while let Some((a, b)) = found(&rest) {
        rest.splice(a..b, [' ', '0']);
    }
    rest
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let set_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    for lp in finditer(&re(r"\bdo\b\s*\{"), clean, part.opening + 1, part.end) {
        let (loop_start, loop_end) = span(&lp, 0);
        let body_open = loop_end - 1;
        let Some(body_end) = close(clean, body_open, '{', '}') else { continue };
        let Some(tail) = re(r"\s*while\s*\(").match_at(&clean[body_end..], 0) else { continue };
        let cond_open = body_end + tail[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, cond_open) else { continue };
        if re(r"\s*;").match_at(&clean[cond_end..], 0).is_none() { continue; }
        let body = &clean[body_open..body_end];
        let cond = &clean[cond_open + 1..cond_end - 1];
        let mut changed = assigned(body);
        changed.extend(assigned(cond));
        let before = &clean[part.opening + 1..loop_start];
        let stop = before.iter().rposition(|&c| c == '{' || c == '}').map_or(-1i64, |p| p as i64);
        let between_start = (part.opening as i64 + 1 + stop + 1) as usize;
        let statements = finditer(&set_re, clean, between_start, loop_start);
        for hit in statements.iter().rev() {
            let var = grp(clean, hit, 1).unwrap().to_vec();
            let (es, ee) = span(hit, 2);
            let expr = strip(&clean[es..ee]).to_vec();
            let (hs, he) = span(hit, 0);
            let prefix = rstrip(&clean[between_start..hs]);
            if let Some(&l) = prefix.last() { if !";{}".contains(l) { continue; } }
            let expr_names = names(&expr);
            if !pure(&expr) || expr_names.contains(&var) { continue; }
            let reads: BTreeSet<Text> = expr_names.into_iter().filter(|n| !is_kw(n)).collect();
            let between = &clean[he..loop_start];
            let v: String = var.iter().collect();
            let word = re(&format!(r"\b{v}\b"));
            let mut stale = changed.clone();
            stale.extend(assigned(between));
            if word.search(body, 0).is_some() || reads.intersection(&stale).next().is_some() { continue; }
            if word.search(between, 0).is_some() || changed.contains(&var) { continue; }
            let Some(use_) = re(&format!(r"(?<![\w.>]){v}\b")).search(cond, 0) else { continue };
            let at = cond_open + 1 + use_[0].unwrap();
            // behind `&&`, `||` or `?` the condition may leave without setting it
            if re(r"&&|\|\||\?").search(&clean[cond_open + 1..at], 0).is_some() { continue; }
            if !unseen_value(&part, &addresses_dropped(clean, &expr)) && [body, between, cond].iter().any(|r| writes_memory(&part, r)) { continue; }
            let mut removal_end = he;
            let line_start = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let start;
            if strip(&source[line_start..hs]).is_empty() && source.get(removal_end) == Some(&'\n') {
                start = line_start;
                removal_end += 1;
            } else {
                start = hs;
            }
            let mut rep = cs(&format!("({v} = "));
            rep.extend_from_slice(strip(&source[es..ee]));
            rep.push(')');
            let edits: Vec<Edit> = vec![(start, removal_end, vec![]), (at, at + var.len(), rep)];
            out.push((cs(FAMILY), edit(source, &edits)));
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_condition_invariant_set.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_global_is_not_read_after_what_may_write_it() {
        let made = |value: &str, more: &str| {
            let src = format!("void f(s32 a) {{\n    s32 v;\n    s32 i;\n\n    i = 0;\n    v = {value};\n    do {{\n        i += 1;\n{more}    }} while (i < v);\n}}\n");
            variants(&cs(&src), &cs("f")).len()
        };
        assert_eq!(made("D_1", ""), 1);
        let held = |decl: &str, value: &str| {
            let src = format!("{decl}\nvoid f(void) {{\n    u8 *v;\n    u8 *p;\n\n    p = g();\n    v = {value};\n    do {{\n        h(p);\n        p += 4;\n    }} while (p != v);\n}}\n");
            variants(&cs(&src), &cs("f")).len()
        };
        assert_eq!(held("extern u8 D_2[];", "D_2 + 0x30"), 1);
        assert_eq!(held("", "sizeof(s32)"), 1);
        assert_eq!(held("extern u8 D_2;", "&D_2 + 0x30"), 1);
        assert_eq!(held("extern u8 *D_2;", "D_2 + 0x30"), 0);
        assert_eq!(made("a * 2", "        g();\n"), 1);
        for more in ["        g();\n", "        D_1 = i;\n", "        *p = i;\n", "        p->x = i;\n"] {
            assert_eq!(made("D_1", more), 0, "{more}");
        }
    }
}
