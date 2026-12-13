//! A field decremented through m2c's temporary and tested (`t = F - 1; F = t; if (t < 0) {`), written back as the
//! game's `if (--F < 0) {`, together with a value masked in a second statement (`b = x >> n; b &= 1;`) written as one
//! expression (`b = (x >> n) & 1;`).
//!
//! Found on a bit writer built by SN64 GCC 2.8.1 (`-G0 -mips3 -O2`, 35 instructions): the target's shifted value,
//! decremented cursor and masked bit sit in `$v0`, `$v1`, `$a0`; the saved best had all three one register round
//! (7 register rows, 35). Each edit alone made it worse or left it (the mask merged: 500, the decrement folded: 35);
//! both together were exact (35 -> 0). Hypothesis: the temporary and the two-statement mask each add a block-local
//! quantity that local-alloc ranks ahead of the shifted value. The two are offered as one child, and each alone.
//! m2c's pointer round trip of the field (`a = (void *) F; t = (u32) a - 1;`) is read as `t = F - 1` too.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "predecrement_test_fold",
    families: &["predecrement_test_fold"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "predecrement_test_fold";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The text without spaces and without the parentheses that wrap all of it, so `(*(s32 *)(p + 4))` and
/// `*(s32 *)(p+4)` compare equal.
fn norm(t: &str) -> String {
    let mut s: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    loop {
        let chars: Vec<char> = s.chars().collect();
        if chars.len() < 2 || chars[0] != '(' || *chars.last().unwrap() != ')' {
            return s;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, &c) in chars.iter().enumerate() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 && i + 1 < chars.len() {
                wraps = false;
                break;
            }
        }
        if !wraps {
            return s;
        }
        s = chars[1..chars.len() - 1].iter().collect();
    }
}

/// A leading cast (`(void *)`, `(u32)`) removed.
fn uncast(t: &str) -> String {
    let s = norm(t);
    let chars: Vec<char> = s.chars().collect();
    if chars.first() == Some(&'(') {
        if let Some(close) = chars.iter().position(|&c| c == ')') {
            let inner = &chars[1..close];
            if close + 1 < chars.len() && inner.iter().all(|&c| is_ident(c) || c == '*') && !inner.is_empty() {
                return norm(&chars[close + 1..].iter().collect::<String>());
            }
        }
    }
    s
}

/// Positions of `name` as a whole identifier in `t[from..to]`.
fn mentions(t: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = from;
    while i + n.len() <= to {
        if t[i..i + n.len()] == n[..]
            && (i == 0 || !is_ident(t[i - 1]))
            && (i + n.len() >= t.len() || !is_ident(t[i + n.len()]))
        {
            out.push(i);
        }
        i += 1;
    }
    out
}

/// The statement ending at the `;` at `semi`: its start (after the previous `;`, `{` or `}`) and its text.
fn statement_before(clean: &[char], semi: usize, floor: usize) -> (usize, String) {
    let mut i = semi;
    while i > floor && !matches!(clean[i - 1], ';' | '{' | '}') {
        i -= 1;
    }
    while i < semi && clean[i].is_whitespace() {
        i += 1;
    }
    (i, text(&clean[i..semi]))
}

/// `lhs = rhs` split at its single plain `=`.
fn assignment(s: &str) -> Option<(String, String)> {
    let chars: Vec<char> = s.chars().collect();
    let mut at = None;
    for i in 0..chars.len() {
        if chars[i] == '=' {
            let before = if i > 0 { chars[i - 1] } else { ' ' };
            let after = chars.get(i + 1).copied().unwrap_or(' ');
            if after == '=' || matches!(before, '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '&' | '|' | '^' | '%') {
                return None;
            }
            if at.is_some() {
                return None;
            }
            at = Some(i);
        }
    }
    let at = at?;
    Some((text(&chars[..at]).trim().to_string(), text(&chars[at + 1..]).trim().to_string()))
}

fn plain_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.chars().next().unwrap().is_ascii_digit()
}

/// `X - 1` as `X`.
fn minus_one(s: &str) -> Option<String> {
    let n = norm(s);
    let base = n.strip_suffix("-1")?;
    if base.is_empty() || base.ends_with(['-', '+', '*', '/']) {
        return None;
    }
    Some(base.to_string())
}

/// Whether a declaration-only mention: the line holds only `type name;`.
fn declaration_line(t: &[char], at: usize) -> bool {
    let start = t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let end = t[at..].iter().position(|&c| c == '\n').map_or(t.len(), |p| at + p);
    let line = text(&t[start..end]);
    let rx = re(r"^\s*[A-Za-z_][\w \t]*[ \t*][A-Za-z_]\w*\s*;\s*$");
    rx.match_at(&line.chars().collect::<Vec<_>>(), 0).is_some()
}

/// Whether every mention of `name` other than at `skip` positions is a declaration or comes before the first loop.
fn dead_elsewhere(clean: &[char], name: &str, opening: usize, end: usize, from: usize, to: usize) -> bool {
    let first_loop = re(r"\b(?:for|while|do|goto)\b")
        .search(&clean[opening..end], 0)
        .map_or(end, |m| opening + m[0].unwrap());
    mentions(clean, name, opening, end)
        .into_iter()
        .all(|at| (at >= from && at < to) || declaration_line(clean, at) || at < first_loop)
}

/// The decrement sites: the span of the staged statements through the `if` condition, and its new condition text.
fn decrement_sites(source: &[char], name: &[char]) -> Vec<Edit> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let test = re(r"\bif\s*\(\s*([A-Za-z_]\w*)\s*<\s*0\s*\)");
    let mut out = vec![];
    for hit in finditer(&test, clean, part.opening, part.end) {
        let (if_start, if_end) = span(&hit, 0);
        let t = text(group(clean, &hit, 1));
        let floor = part.opening + 1;
        let mut k = if_start;
        while k > floor && clean[k - 1].is_whitespace() {
            k -= 1;
        }
        if k <= floor || clean[k - 1] != ';' {
            continue;
        }
        let (store_start, store) = statement_before(clean, k - 1, floor);
        let Some((field, value)) = assignment(&store) else { continue };
        if norm(&value) != t || plain_ident(&field) && field == t {
            continue;
        }
        let mut k2 = store_start;
        while k2 > floor && clean[k2 - 1].is_whitespace() {
            k2 -= 1;
        }
        if k2 <= floor || clean[k2 - 1] != ';' {
            continue;
        }
        let (stage_start, stage) = statement_before(clean, k2 - 1, floor);
        let Some((lhs, rhs)) = assignment(&stage) else { continue };
        if lhs != t {
            continue;
        }
        let Some(base) = minus_one(&rhs) else { continue };
        let base = uncast(&base);
        let mut first = stage_start;
        let mut carrier: Option<String> = None;
        if base != norm(&field) {
            // m2c's round trip: `a = (cast) F; t = (cast) a - 1;`
            if !plain_ident(&base) {
                continue;
            }
            let mut k3 = stage_start;
            while k3 > floor && clean[k3 - 1].is_whitespace() {
                k3 -= 1;
            }
            if k3 <= floor || clean[k3 - 1] != ';' {
                continue;
            }
            let (load_start, load) = statement_before(clean, k3 - 1, floor);
            let Some((a, from)) = assignment(&load) else { continue };
            if a != base || uncast(&from) != norm(&field) {
                continue;
            }
            first = load_start;
            carrier = Some(a);
        }
        if field.contains("++") || field.contains("--") || field.contains('(') && re(r"[A-Za-z_]\w*\s*\(").search(&field.chars().collect::<Vec<_>>(), 0).is_some_and(|m| {
            // a call in the lvalue: never duplicate or reorder it
            let f: Vec<char> = field.chars().collect();
            let word = text(&f[m[0].unwrap()..m[1].unwrap()]);
            !word.trim_end_matches(['(', ' ']).chars().all(|c| c.is_ascii_digit())
        }) {
            continue;
        }
        if !dead_elsewhere(clean, &t, part.opening, part.end, first, if_end) {
            continue;
        }
        if let Some(a) = &carrier {
            if !dead_elsewhere(clean, a, part.opening, part.end, first, if_end) {
                continue;
            }
        }
        let field_src = text(&source[store_start..store_start + store.find('=').unwrap()]).trim().to_string();
        out.push((first, if_end, cs(&format!("if (--{field_src} < 0)"))));
    }
    out
}

/// `b = E; b &= K;` (or `|=`, `^=`) as `b = (E) & K;`.
fn mask_sites(source: &[char], name: &[char]) -> Vec<Edit> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let rx = re_m(r"^([ \t]*)([A-Za-z_]\w*)[ \t]*=(?!=)[ \t]*([^;={}]+?)[ \t]*;\s*\2[ \t]*([&|^])=[ \t]*([^;={}]+?)[ \t]*;");
    let mut out = vec![];
    for hit in finditer(&rx, clean, part.opening, part.end) {
        let var = text(group(clean, &hit, 2));
        let (es, ee) = span(&hit, 3);
        let (ks, ke) = span(&hit, 5);
        if !mentions(clean, &var, es, ee).is_empty() || !mentions(clean, &var, ks, ke).is_empty() {
            continue;
        }
        let expr = text(&source[es..ee]);
        let mask = text(&source[ks..ke]);
        let op = text(group(clean, &hit, 4));
        let indent = text(group(clean, &hit, 1));
        let (s, e) = span(&hit, 0);
        out.push((s, e, cs(&format!("{indent}{var} = ({expr}) {op} {mask};"))));
    }
    out
}

/// `variants(source, name)`: the decrement folded and the mask merged together first, then each alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let decrements = decrement_sites(source, name);
    if decrements.is_empty() {
        return vec![];
    }
    let masks = mask_sites(source, name);
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |edits: Vec<Edit>, out: &mut Vec<(Text, Text)>| {
        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, c)| *c == child) && out.len() < LIMIT {
            out.push((cs(FAMILY), child));
        }
    };
    let overlaps = |a: &Edit, b: &Edit| a.0 < b.1 && b.0 < a.1;
    let mut all: Vec<Edit> = decrements.clone();
    for m in &masks {
        if !all.iter().any(|d| overlaps(d, m)) {
            all.push(m.clone());
        }
    }
    if !masks.is_empty() {
        push(all, &mut out);
    }
    push(decrements.clone(), &mut out);
    for d in &decrements {
        for m in &masks {
            if !overlaps(d, m) {
                push(vec![d.clone(), m.clone()], &mut out);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "predecrement_test_fold.variants" => Some(list(&variants(&text_of(a[0]), &text_of(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"void func_80011460(void *arg0, s32 arg1, s32 arg2) {
  s32 temp_v1_b1;
    s32 bit;
    s32 var_a2;
    u8 *temp_a0;
    u8 *temp_v0;

    var_a2 = arg2 - 1;
for (;;)
{
    if (var_a2 >= 0) {
        bit = arg1 >> var_a2;
        bit &= 1;
        temp_a0 = (void *) (*(s32 *)((s8 *)arg0 + 4)); arg2 = (u32) temp_a0 - 1;
        (*(s32 *)((s8 *)arg0 + 4)) = arg2;
        if (arg2 < 0) {
            (*(s32 *)((s8 *)arg0 + 4)) = 7;
        }
        if (bit) {
            temp_v0 = (*(u8 **)((s8 *)arg0 + 0));
            temp_v1_b1 = 1 << (*(s32 *)((s8 *)arg0 + 4)); *temp_v0 |= temp_v1_b1;
        }
        var_a2 -= 1;
        continue;
    }
break;
}
}
"#;

    #[test]
    fn folds_round_trip_decrement_and_mask_together() {
        let out = variants(&cs(SAVED), &cs("func_80011460"));
        assert!(!out.is_empty());
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("if (--(*(s32 *)((s8 *)arg0 + 4)) < 0) {"), "{first}");
        assert!(first.contains("bit = (arg1 >> var_a2) & 1;"), "{first}");
        assert!(!first.contains("temp_a0 ="));
        assert!(!first.contains("arg2 = (u32)"));
        // the decrement alone is offered too
        assert!(out.iter().any(|(_, c)| {
            let c: String = c.iter().collect();
            c.contains("if (--(") && c.contains("bit &= 1;")
        }));
    }

    #[test]
    fn folds_plain_temporary() {
        let src = "void f(S *p, s32 v) {\n    s32 t;\n    while (v) {\n        t = p->count - 1;\n        p->count = t;\n        if (t < 0) {\n            p->count = 7;\n        }\n        v--;\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 1);
        let c: String = out[0].1.iter().collect();
        assert!(c.contains("if (--p->count < 0) {"), "{c}");
        assert!(!c.contains("t = p->count - 1;"));
    }

    #[test]
    fn keeps_a_temporary_read_later() {
        let src = "void f(S *p, s32 v) {\n    s32 t;\n    while (v) {\n        t = p->count - 1;\n        p->count = t;\n        if (t < 0) {\n            p->count = 7;\n        }\n        v = t;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
