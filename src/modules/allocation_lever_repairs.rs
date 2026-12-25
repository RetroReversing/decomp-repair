//! allocation_lever_repairs.py: small rewrites that change only which registers gcc chooses (operand order, independent
//! statement order, compound assignments written out, declaration order, field-store swaps). `variants(source, name)` and
//! `field_store_swaps(source, name)`; `None`: Python raises (`int(offset, 0)` of a leading-zero decimal offset).
use super::csource::{blank, find, unbraced_body};
use super::pattern_repairs::{close, close_paren, re, re_m};
use super::statement_slide::{effects, Key as Dependency};
use super::wave3_m_util::{finditer, fullmatch, grp, int0, rstrip, strip};
use super::cs;
use crate::scan::operator_cuts;

type Text = Vec<char>;

const FAMILY: &str = "allocation_lever";
const COMMUTATIVE: &str = "+*&|^";
const LIMIT: usize = 24;
const FIELD_LIMIT: usize = 64;
const IDENT: &str = r"[A-Za-z_]\w*";

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}

struct Stmt {
    start: usize,
    end: usize,
    body: (usize, usize),
}

fn assign_re() -> crate::pyre::Regex {
    re(&format!(r"^({IDENT}|\*?\(?[^=]*?\)?)\s*([-+*/&|^]|<<|>>)?=(?!=)\s*(.+);$"))
}

/// `_swaps(expr)`.
fn swaps(expr: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let cuts = operator_cuts(expr, &COMMUTATIVE.chars().collect::<Vec<_>>());
    if cuts.len() != 1 {
        let (mut pieces, mut last) = (vec![], 0usize);
        for &(i, _) in &cuts {
            pieces.push(expr[last..i].to_vec());
            last = i + 1;
        }
        pieces.push(expr[last..].to_vec());
        let ops: Vec<char> = cuts.iter().map(|c| c.1).collect();
        for k in 0..ops.len() {
            if k + 1 < pieces.len() && (k == 0 || ops[k - 1] == ops[k]) && (k + 1 == ops.len() || ops[k + 1] == ops[k]) {
                let mut sw = pieces.clone();
                let (a, b) = (strip(&sw[k + 1]).to_vec(), strip(&sw[k]).to_vec());
                sw[k] = a;
                sw[k + 1] = b;
                let mut text: Text = vec![];
                for (j, p) in sw.iter().enumerate() {
                    if j == 0 {
                        text.extend_from_slice(p);
                    } else {
                        text.push(' ');
                        text.push(ops[j - 1]);
                        text.push(' ');
                        text.extend_from_slice(strip(p));
                    }
                }
                let text = strip(&text).to_vec();
                if ops.iter().all(|&o| o == ops[0]) && text != strip(expr) {
                    out.push(text);
                }
            }
        }
        return out;
    }
    let (i, ch) = cuts[0];
    let (a, b) = (strip(&expr[..i]), strip(&expr[i + 1..]));
    if !a.is_empty() && !b.is_empty() {
        out.push(t(&[b, &[' ', ch, ' '], a]));
    }
    for (side, other, left) in [(a, b, true), (b, a, false)] {
        if side.first() == Some(&'(') && close_paren(side, 0) == Some(side.len()) {
            for inner in swaps(&side[1..side.len() - 1]) {
                if left {
                    out.push(t(&[&cs("("), &inner, &cs(") "), &[ch], &cs(" "), other]));
                } else {
                    out.push(t(&[other, &cs(" "), &[ch], &cs(" ("), &inner, &cs(")")]));
                }
            }
        }
    }
    out
}

fn writes_in_expression(value: &[char]) -> bool {
    re(r"\+\+|--|(?:<<|>>)=|(?<![=!<>])=(?!=)").search(value, 0).is_some()
}

fn independent_scalar_assignments(first: &[char], second: &[char]) -> bool {
    let assign = assign_re();
    let identifier = cs(IDENT);
    for statement in [first, second] {
        let Some(m) = assign.match_at(statement, 0) else { return false };
        if fullmatch(&[&identifier], 0, strip(grp(statement, &m, 1).unwrap())).is_none() {
            return false;
        }
        let rhs = grp(statement, &m, 3).unwrap();
        if writes_in_expression(rhs) || re(r"\)\s*\(").search(rhs, 0).is_some() {
            return false;
        }
    }
    let (Ok(Some((first_writes, first_reads))), Ok(Some((second_writes, second_reads)))) =
        (effects(first), effects(second))
    else { return false };
    // Indirect field identities do not prove independence across pointer bases.
    if first_reads.iter().chain(&second_reads).any(|key| !matches!(key, Dependency::V(_))) {
        return false;
    }
    first_writes.is_disjoint(&second_writes)
        && first_writes.is_disjoint(&second_reads)
        && second_writes.is_disjoint(&first_reads)
}

#[derive(PartialEq)]
enum Key {
    Int(i128),
    Name(Text),
}

/// `_field_store(body)`: `Ok(None)` is Python's `None`; `Err`: Python raises.
fn field_store(body: &[char]) -> Result<Option<(Text, Key, i128)>, ()> {
    let pat = re(&format!(
        r"^(?:\(\(\s*([\w\s]+?)\s*\*\s*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\)\)\s*->\s*({IDENT})|({IDENT})\s*(?:->|\.)\s*({IDENT}))\s*=\s*([^=;]+);$"
    ));
    let Some(m) = pat.match_at(body, 0) else { return Ok(None) };
    let value = strip(grp(body, &m, 7).unwrap());
    if re(&format!(r"^-?(?:0[xX][0-9a-fA-F]+|\d+|{IDENT})[uUlL]*$")).match_at(value, 0).is_none() {
        return Ok(None);
    }
    if let Some(base) = grp(body, &m, 2) {
        let ty = strip(grp(body, &m, 1).unwrap());
        let Some(size) = re(r"(?:^|[^a-z0-9])[suf](8|16|32|64)$").search(ty, 0) else { return Ok(None) };
        let width = match grp(ty, &size, 1).unwrap().iter().collect::<String>().as_str() {
            "8" => 1,
            "16" => 2,
            "32" => 4,
            _ => 8,
        };
        let off = grp(body, &m, 3).unwrap();
        if !off.iter().all(|c| c.is_ascii()) {
            return Err(());
        }
        let v = int0(off)?.ok_or(())?;
        return Ok(Some((base.to_vec(), Key::Int(v as i128), width)));
    }
    Ok(Some((grp(body, &m, 5).unwrap().to_vec(), Key::Name(grp(body, &m, 6).unwrap().to_vec()), 0)))
}

fn distinct(a: &(Text, Key, i128), b: &(Text, Key, i128)) -> bool {
    match (&a.1, &b.1) {
        (Key::Int(x), Key::Int(y)) => x != y && (x - y).abs() >= a.2.max(b.2),
        (Key::Name(x), Key::Name(y)) => x != y,
        _ => false,
    }
}

fn pair_swapped(source: &[char], first: &Stmt, second: &Stmt) -> Text {
    t(&[
        sl(source, 0, first.start),
        sl(source, second.start, second.end),
        &cs("\n"),
        sl(source, first.start, first.end),
        sl(source, second.end, source.len()),
    ])
}

fn field_swaps(source: &[char], clean: &[char], statements: &[Stmt], decl: &[bool]) -> Result<Vec<Text>, ()> {
    let mut out: Vec<Text> = vec![];
    for k in 0..statements.len().saturating_sub(1) {
        let (first, second) = (&statements[k], &statements[k + 1]);
        if decl[k] || decl[k + 1] || !strip(sl(clean, first.end, second.start)).is_empty() || unbraced_body(clean, first.body.0) {
            continue;
        }
        let a = field_store(strip(sl(clean, first.body.0, first.body.1)))?;
        let b = field_store(strip(sl(clean, second.body.0, second.body.1)))?;
        if let (Some(a), Some(b)) = (a, b) {
            if a.0 == b.0 && distinct(&a, &b) {
                let text = pair_swapped(source, first, second);
                if !out.contains(&text) && out.len() < FIELD_LIMIT {
                    out.push(text);
                }
            }
        }
    }
    Ok(out)
}

/// The statements of the function body and which of them are plain declarations.
fn statements_of(source: &[char], name: &[char]) -> Option<(Text, Vec<Stmt>, Vec<bool>)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}')?;
    let stmt = re_m(r"^([ \t]*)([^\n{};]*[^\s{};][^\n{};]*;)[ \t]*$");
    let skip = re(r"\s*(?:return|goto|break|continue|case|default|if|for|while|do|else)\b");
    let decl = re(&format!(r"\s*(?:(?:unsigned|signed|const|volatile|register)\s+)*{IDENT}[\s*]+{IDENT}\s*;$"));
    let mut statements = vec![];
    for m in finditer(&stmt, &clean, opening + 1, end) {
        let body = sl(&clean, m[4].unwrap(), m[5].unwrap());
        if skip.match_at(body, 0).is_some() {
            continue;
        }
        statements.push(Stmt { start: m[0].unwrap(), end: m[1].unwrap(), body: (m[4].unwrap(), m[5].unwrap()) });
    }
    let flags = statements.iter().map(|s| decl.match_at(sl(&clean, s.body.0, s.body.1), 0).is_some()).collect();
    Some((clean, statements, flags))
}

/// `field_store_swaps(source, name)`.
pub fn field_store_swaps(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((clean, statements, decl)) = statements_of(source, name) else { return Some(vec![]) };
    Some(field_swaps(source, &clean, &statements, &decl).ok()?.into_iter().map(|x| (cs(FAMILY), x)).collect())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((clean, statements, decl)) = statements_of(source, name) else { return Some(vec![]) };
    let mut result: Vec<Text> = vec![];
    let emit = |text: Text, result: &mut Vec<Text>| {
        if text != source && !result.contains(&text) && result.len() < LIMIT {
            result.push(text);
        }
    };
    let field = field_swaps(source, &clean, &statements, &decl).ok()?;
    let assign = assign_re();
    for (k, m) in statements.iter().enumerate() {
        if decl[k] {
            continue;
        }
        let body = sl(source, m.body.0, m.body.1);
        let Some(a) = assign.match_at(body, 0) else { continue };
        let rhs = grp(body, &a, 3).unwrap();
        if writes_in_expression(rhs) {
            continue;
        }
        let rhs_start = a[6].unwrap();
        for sw in swaps(rhs) {
            emit(t(&[sl(source, 0, m.body.0), sl(body, 0, rhs_start), &sw, &cs(";"), sl(source, m.body.1, source.len())]), &mut result);
        }
        let lhs = strip(grp(body, &a, 1).unwrap());
        let op = grp(body, &a, 2);
        if let Some(op) = op {
            let single = op.len() == 1 && (COMMUTATIVE.contains(op[0]) || op[0] == '-' || op[0] == '/');
            if single && fullmatch(&[&cs(IDENT)], 0, lhs).is_some() {
                let o = op[0];
                let first = t(&[lhs, &cs(" = "), lhs, &cs(" "), &[o], &cs(" ("), rhs, &cs(")")]);
                emit(t(&[sl(source, 0, m.body.0), &first, &cs(";"), sl(source, m.body.1, source.len())]), &mut result);
                if COMMUTATIVE.contains(o) {
                    let second = t(&[lhs, &cs(" = ("), rhs, &cs(") "), &[o], &cs(" "), lhs]);
                    emit(t(&[sl(source, 0, m.body.0), &second, &cs(";"), sl(source, m.body.1, source.len())]), &mut result);
                }
            }
        }
    }
    let ordered_accesses = re(r"\b(?:volatile|_Atomic|asm|__asm|__asm__)\b").search(&clean, 0).is_some();
    if !ordered_accesses {
        for k in 0..statements.len().saturating_sub(1) {
            let (first, second) = (&statements[k], &statements[k + 1]);
            // an unbraced body stays under its `if`: only the first of a pair can be one
            if decl[k] || decl[k + 1] || !strip(sl(&clean, first.end, second.start)).is_empty() || unbraced_body(&clean, first.body.0) {
                continue;
            }
            let first_stmt = strip(sl(&clean, first.body.0, first.body.1));
            let second_stmt = strip(sl(&clean, second.body.0, second.body.1));
            if independent_scalar_assignments(first_stmt, second_stmt) {
                emit(pair_swapped(source, first, second), &mut result);
            }
        }
    }
    let decls: Vec<&Stmt> = statements.iter().zip(&decl).filter(|(_, &d)| d).map(|(s, _)| s).collect();
    for m in decls.iter().skip(1) {
        let top = decls[0];
        let line_end = clean[m.end.min(clean.len())..].iter().position(|&c| c == '\n').map_or(0, |p| m.end + p + 1);
        let line = sl(source, m.start, line_end);
        emit(
            t(&[sl(source, 0, top.start), line, sl(source, top.start, m.start), sl(source, line_end, source.len())]),
            &mut result,
        );
    }
    let before = result.clone();
    for x in field {
        if !before.contains(&x) {
            result.push(x);
        }
    }
    Some(result.into_iter().map(|x| (cs(FAMILY), x)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: Option<Vec<(Text, Text)>>| r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])));
    let _ = rstrip(&[]);
    match name {
        "allocation_lever_repairs.variants" => Some(out(variants(&text(a[0]), &text(a[1])))),
        "allocation_lever_repairs.field_store_swaps" => Some(out(field_store_swaps(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter()
            .map(|(_, text)| text.into_iter().collect()).collect()
    }

    #[test]
    fn pointer_captures_keep_their_slot_order() {
        let source = r#"
void f(Command *cursor) {
    Command *first;
    Command *second;

    first = cursor++;
    second = cursor++;
    (first)->word = 5;
    (second)->word = 7;
}
"#;
        assert!(children(source).iter().all(|s| {
            s.contains("first = cursor++;\n    second = cursor++;")
                && s.contains("(first)->word = 5;\n    (second)->word = 7;")
        }));
    }

    #[test]
    fn prefix_postfix_and_nested_writes_block_statement_swaps() {
        for rhs in ["++cursor", "cursor--", "(cursor = next)", "(cursor += 1)", "(cursor <<= 1)"] {
            let first = format!("first = {rhs};");
            let second = "second = cursor;";
            let source = format!("void f(int cursor, int next) {{\n    int first;\n    int second;\n    {first}\n    {second}\n}}");
            let children = children(&source);
            assert!(!children.is_empty());
            assert!(children.iter().all(|s| s.contains(&format!("{first}\n    {second}"))), "{rhs}");
        }
    }

    #[test]
    fn an_unbraced_body_is_not_swapped_with_the_statement_after_it() {
        for (first, second) in [("a = 1;", "b = 2;"), ("p->x = 1;", "p->y = 2;")] {
            for head in ["if (c)", "if (c)\n        g();\n    else", "while (g())"] {
                let source = format!("void f(R *p, int c) {{\n    int a;\n    int b;\n    {head}\n        {first}\n    {second}\n}}\n");
                assert!(children(&source).iter().all(|s| s.find(first) < s.find(second)), "{source}");
            }
            let source = format!("void f(R *p, int c) {{\n    int a;\n    int b;\n    if (c) {{\n        {first}\n        {second}\n    }}\n}}\n");
            assert!(children(&source).iter().any(|s| s.find(first) > s.find(second)), "{source}");
        }
    }

    #[test]
    fn keeps_independent_scalar_swaps_and_preserves_observable_order() {
        let source = "void f(int *ptr) {\n    int a;\n    int b;\n    a = 1;\n    b = 2;\n}\n";
        assert!(children(source).iter().any(|s| s.contains("b = 2;\n    a = 1;")));
        for (source, reversed) in [
            (source.replace("int a;", "volatile int a;"), "b = 2;\n    a = 1;"),
            (source.replace("b = 2;", "b = *ptr;"), "b = *ptr;\n    a = 1;"),
            (source.replace("a = 1;", "*ptr = 1;"), "b = 2;\n    *ptr = 1;"),
            (source.replace("b = 2;", "b = a + 2;"), "b = a + 2;\n    a = 1;"),
        ] {
            assert!(children(&source).iter().all(|s| !s.contains(reversed)), "{source}");
        }
    }
}
