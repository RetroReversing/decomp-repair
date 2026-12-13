//! Two pointer locals that take turns, written as one variable.
//! Require a function-level handoff and rule out nonlocal entry or back edges
//! that could reach earlier reads after the second pointer overwrites the first.
//! `variants` answers `None` ("keep the Python") when no newline follows the body's `{` (Python then loops on `find` = -1).
use super::integer_repair_support::{view, IDENT};
use super::line_scan::apply;
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "pointer_local_merge";
const LIMIT: usize = 8;

fn py_strip(t: &[char]) -> &[char] {
    use crate::scan::py_isspace;
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    let b = t.len() - t[a..].iter().rev().take_while(|&&c| py_isspace(c)).count();
    &t[a..b.max(a)]
}

fn norm(t: &[char]) -> Vec<Text> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.to_vec()).collect()
}

/// `_mentions(clean, name, start, end)` as `(start, end)` offsets relative to `start`.
fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let esc: String = escape(name).iter().collect();
    let seg = slice(clean, start, end);
    re(&format!(r"(?<![\w.>]){esc}\b")).find_all(seg).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

struct Decl {
    start: usize,
    end: usize,
    ty: Text,
    name: Text,
}

/// The second pointer must be assigned at the start of a statement in the
/// function's outer compound. A brace depth check alone would miss an unbraced
/// loop or a write inside a larger expression.
fn outer_statement_start(prefix: &[char]) -> bool {
    let Some(last) = prefix.iter().rfind(|&&c| !crate::scan::py_isspace(c)) else {
        return true;
    };
    if !matches!(last, ';' | '}') {
        return false;
    }
    let depth = prefix.iter().fold((0i32, 0i32, 0i32), |(b, p, s), ch| match ch {
        '{' => (b + 1, p, s),
        '}' => (b - 1, p, s),
        '(' => (b, p + 1, s),
        ')' => (b, p - 1, s),
        '[' => (b, p, s + 1),
        ']' => (b, p, s - 1),
        _ => (b, p, s),
    });
    depth == (0, 0, 0)
}

/// `variants(source, name, header='')`; the header is unused.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let generic = re(r"(?:[ \t]*[A-Za-z_][\w \t*]*[\w\]](?:\s*\[[^\]]*\])?\s*;[ \t]*)\Z");
    let decl_re = re_m(&format!(r"^[ \t]*((?:{IDENT}[ \t]+)*{IDENT}[ \t]*\*+)[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    let mut decls: Vec<Decl> = vec![];
    let nl = |from: usize| -> Option<usize> { clean.get(from..)?.iter().position(|&c| c == '\n').map(|p| p + from) };
    let mut at = nl(start)? + 1;
    while at < end {
        let line_end = nl(at)?;
        let line = slice(clean, at, line_end);
        if !py_strip(line).is_empty() && generic.match_at(line, 0).is_none() {
            break;
        }
        if let Some(m) = decl_re.match_at(clean, at) {
            decls.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), ty: grp(clean, &m, 1).unwrap().to_vec(), name: grp(clean, &m, 2).unwrap().to_vec() });
        }
        at = line_end + 1;
    }
    if decls.len() < 2 {
        return Some(vec![]);
    }
    let body_start = at;
    let body = slice(clean, body_start, end);
    if re(r"\b(?:goto|setjmp|_setjmp|sigsetjmp|__builtin_setjmp)\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let kw = re(r"\b(?:volatile|register|static|extern|_Atomic)\b");
    // (name, decl index, first mention, last mention); a repeated name keeps its first position, as a dict does
    let mut info: Vec<(Text, usize, usize, usize)> = vec![];
    for (di, d) in decls.iter().enumerate() {
        let esc: String = escape(&d.name).iter().collect();
        if kw.search(&d.ty, 0).is_some() || re(&format!(r"(?&)\s*(?:\(\s*)*{esc}\b")).search(body, 0).is_some() {
            continue;
        }
        let hits = mentions(clean, &d.name, body_start, end);
        let Some(first) = hits.first() else { continue };
        if re(r"\s*=(?!=)").match_at(slice(clean, body_start + first.1, end), 0).is_none() {
            continue;
        }
        let val = (d.name.clone(), di, body_start + first.0, body_start + hits.last().unwrap().0);
        match info.iter_mut().find(|e| e.0 == d.name) {
            Some(e) => *e = val,
            None => info.push(val),
        }
    }
    let mut ranked: Vec<(usize, Text, Text)> = vec![];
    for (a, da, _, last_a) in &info {
        for (b, db, first_b, _) in &info {
            if a != b && norm(&decls[*da].ty) == norm(&decls[*db].ty) && last_a < first_b
                && outer_statement_start(&clean[body_start..*first_b])
            {
                ranked.push((first_b - last_a, a.clone(), b.clone()));
            }
        }
    }
    ranked.sort();
    let mut out = vec![];
    for (_, a, b) in ranked.into_iter().take(LIMIT) {
        let (_, di, _, _) = info.iter().find(|e| e.0 == b).unwrap();
        let db = &decls[*di];
        let mut edits: Vec<Edit> = vec![(db.start, db.end, vec![])];
        for (s, e) in mentions(clean, &b, body_start, end) {
            edits.push((body_start + s, body_start + e, a.clone()));
        }
        out.push((FAMILY.to_string(), apply(source, &edits)));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_local_merge_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "void update(int count) {
    u16 *counter_ptr;
    u16 *cell_ptr;

    counter_ptr = &counter;
    while (count--) {
        if (*counter_ptr != 0) {
            cell_ptr = &table[count];
            *cell_ptr -= 1;
        }
    }
}
";

    #[test]
    fn a_loop_back_edge_can_reach_the_earlier_pointer_read() {
        assert!(variants(&cs(LOOP), &cs("update"), &[]).unwrap().is_empty());
    }

    #[test]
    fn a_later_outer_statement_can_reuse_a_pointer_after_a_loop() {
        let source = LOOP.replace(
            "        if (*counter_ptr != 0) {\n            cell_ptr = &table[count];\n            *cell_ptr -= 1;\n        }\n    }",
            "        use(*counter_ptr);\n    }\n    cell_ptr = &table[0];\n    *cell_ptr -= 1;",
        );
        let proposals = variants(&cs(&source), &cs("update"), &[]).unwrap();
        assert_eq!(proposals.len(), 1);
        let child: String = proposals[0].1.iter().collect();
        assert!(child.contains("counter_ptr = &table[0];\n    *counter_ptr -= 1;"));
    }

    #[test]
    fn an_unbraced_loop_or_a_goto_does_not_establish_a_handoff() {
        let unbraced = "void f(int count) {
    u16 *a;
    u16 *b;

    a = &counter;
    while (count-- && *a)
        b = &table[count];
}
";
        let backward = "void f(int count) {
    u16 *a;
    u16 *b;

    a = &counter;
again:
    use(*a);
    b = &table[count];
    *b -= 1;
    if (--count) goto again;
}
";
        for source in [unbraced, backward] {
            assert!(variants(&cs(source), &cs("f"), &[]).unwrap().is_empty());
        }
    }

    #[test]
    fn a_pointer_with_an_observable_slot_is_not_reused() {
        let source = "void f(void) {
    u16 *a;
    u16 *b;

    a = &counter;
    save(&(a));
    b = &table[0];
    *b -= 1;
}
";
        assert!(variants(&cs(source), &cs("f"), &[]).unwrap().is_empty());
    }
}
