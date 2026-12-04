//! Rust-only repair: two ways a function-level local takes over a value m2c gave its own name.
//!
//! - `dead_local_reuse`: a local whose every mention lies in one stretch that starts by assigning it (m2c's
//!   `temp_a0_2 = p->m48; if (temp_a0_2 != NULL) { ... }`), written as another local of the same declared type that is
//!   not mentioned in the stretch and is assigned again before it is next read (the game reused its entity pointer).
//!   The value then shares that local's pseudo, its priority and its saved register.
//! - `symbol_base_local`: a global read through a cast of its address, `((T *)&SYM)[i]`, read through a pointer local
//!   set to it on the line before (`base = (T *)&SYM; ... base[i]`), or before the bare `{ }` scope holding the
//!   statement, the local declared with the function's own.
//!
//! Both from a 970-instruction scoring routine (SN64 GCC 2.8.1, `-O2`): the entity pointer reuse moved its last
//! saved-register row (1045 -> 1030, and 280 -> 70 once the test read the field: `guard_member_copy`), and the counts
//! base local put the table address in the target's `$a2` (355 -> 280). Offered only outside loops; a local whose next
//! mention after the stretch reads it is never taken over.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_local_reuse",
    families: &["dead_local_reuse", "symbol_base_local"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const MAX_CHILDREN: usize = 12;
const MAX_BASE_CHILDREN: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn mention_re(v: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){v}\b"))
}

/// Function-level declarations `T name;` at the top of the body: (type text, name, start, end of line).
fn top_decls(clean: &[char], opening: usize, end: usize) -> Vec<(String, String, usize, usize)> {
    let decl = re(r"(?m)^([ \t]*)((?:(?:unsigned|signed|const|volatile|struct)\s+)*[A-Za-z_]\w*(?:\s*\*)*)\s*([A-Za-z_]\w*)\s*;[ \t]*\n");
    let mut out = vec![];
    let mut i = opening + 1;
    while i < end {
        while i < end && (clean[i] == '\n') {
            i += 1;
        }
        let Some(m) = decl.match_at(clean, i) else { break };
        let ty = s(&clean[m[4].unwrap()..m[5].unwrap()]).split_whitespace().collect::<Vec<_>>().join(" ");
        let name = s(&clean[m[6].unwrap()..m[7].unwrap()]);
        if ["return", "goto", "break", "continue"].contains(&ty.as_str()) {
            break;
        }
        out.push((ty, name, m[0].unwrap(), m[1].unwrap()));
        i = m[1].unwrap();
    }
    out
}

fn inside_loop(clean: &[char], opening: usize, at: usize) -> bool {
    let mut stack: Vec<bool> = vec![];
    for i in opening + 1..at {
        match clean[i] {
            '{' => {
                let mut k = i;
                while k > 0 && clean[k - 1].is_whitespace() {
                    k -= 1;
                }
                let mut is_loop = k >= 2 && s(&clean[k - 2..k]) == "do" && (k == 2 || !is_word(clean[k - 3]));
                if !is_loop && k > 0 && clean[k - 1] == ')' {
                    let mut depth = 0i64;
                    let mut j = k - 1;
                    loop {
                        match clean[j] {
                            ')' => depth += 1,
                            '(' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        if j == 0 {
                            break;
                        }
                        j -= 1;
                    }
                    while j > 0 && clean[j - 1].is_whitespace() {
                        j -= 1;
                    }
                    for w in ["for", "while"] {
                        let n = w.len();
                        if j >= n && s(&clean[j - n..j]) == w && (j == n || !is_word(clean[j - n - 1])) {
                            is_loop = true;
                        }
                    }
                }
                stack.push(is_loop);
            }
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.iter().any(|b| *b)
}

fn assigns_at(clean: &[char], at: usize, v_len: usize) -> bool {
    let mut j = at + v_len;
    while j < clean.len() && (clean[j] == ' ' || clean[j] == '\t') {
        j += 1;
    }
    clean.get(j) == Some(&'=') && clean.get(j + 1) != Some(&'=')
}

fn dead_local_reuse(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let decls = top_decls(clean, opening, end);
    let body_start = decls.last().map_or(opening + 1, |d| d.3);
    let mut out = vec![];
    for (ty, x, ds, de) in &decls {
        let r = mention_re(x);
        let uses: Vec<(usize, usize)> = finditer(&r, clean, body_start, end).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        if uses.len() < 2 || !assigns_at(clean, uses[0].0, x.len()) {
            continue;
        }
        let (first, last) = (uses[0].0, uses[uses.len() - 1].1);
        if inside_loop(clean, opening, first) {
            continue;
        }
        let mut best: Vec<(usize, Text)> = vec![];
        for (ty2, y, _, _) in &decls {
            if y == x || ty2 != ty {
                continue;
            }
            let ry = mention_re(y);
            let ys: Vec<usize> = finditer(&ry, clean, body_start, end).iter().map(|m| m[0].unwrap()).collect();
            if ys.iter().any(|&a| a >= first && a < last) {
                continue;
            }
            match ys.iter().find(|&&a| a >= last) {
                Some(&next) if assigns_at(clean, next, y.len()) => {}
                _ => continue,
            }
            let Some(&before) = ys.iter().filter(|&&a| a < first).last() else { continue };
            let mut edits: Vec<(usize, usize, Text)> = uses.iter().map(|&(a, b)| (a, b, cs(y))).collect();
            edits.push((*ds, *de, vec![]));
            edits.sort_by_key(|e| e.0);
            best.push((first - before, edit(source, &edits)));
        }
        best.sort_by_key(|b| b.0);
        out.extend(best.into_iter().take(2).map(|b| b.1));
        if out.len() >= MAX_CHILDREN {
            break;
        }
    }
    out
}

fn symbol_base_local(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let decls = top_decls(clean, opening, end);
    let Some(last) = decls.last() else { return vec![] };
    let cast = re(r"\(\(\s*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s*\*\s*\)\s*&\s*([A-Za-z_]\w*)\s*\)\s*\[");
    let mut out = vec![];
    for m in finditer(&cast, clean, last.3, end) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap() - 1);
        let ty = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let sym = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        let name = format!("{}_base", sym.trim_start_matches(|c: char| c == 's' || c == 'g').to_lowercase());
        if mention_re(&name).search(clean, 0).is_some() {
            continue;
        }
        let stmt_ls = source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        // also before a bare `{ ... }` scope that holds the statement (its value then lives in the outer block)
        let mut places = vec![stmt_ls];
        let mut depth = 0i64;
        let mut k = a;
        while k > opening + 1 {
            k -= 1;
            match clean[k] {
                '}' => depth += 1,
                '{' if depth > 0 => depth -= 1,
                '{' => {
                    let bl = clean[..k].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                    if clean[bl..k].iter().all(|c| *c == ' ' || *c == '\t') && bl != stmt_ls {
                        places.push(bl);
                    }
                    break;
                }
                _ => {}
            }
        }
        let decl_ind: String = source[last.2..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        for ls in places {
            let ind: String = source[ls..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let decl_text = format!("{decl_ind}{ty} *{name};\n");
            let assign_text = format!("{ind}{name} = ({ty} *)&{sym};\n");
            let mut edits = if ls == last.3 {
                vec![(ls, ls, cs(&format!("{decl_text}{assign_text}"))), (a, b, cs(&name))]
            } else {
                vec![(last.3, last.3, cs(&decl_text)), (ls, ls, cs(&assign_text)), (a, b, cs(&name))]
            };
            edits.sort_by_key(|e| e.0);
            out.push(edit(source, &edits));
        }
        if out.len() >= MAX_BASE_CHILDREN {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    for t in dead_local_reuse(source, &part.clean, part.opening, part.end) {
        if t != source {
            out.push((cs("dead_local_reuse"), t));
        }
    }
    for t in symbol_base_local(source, &part.clean, part.opening, part.end) {
        if t != source {
            out.push((cs("symbol_base_local"), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_local_reuse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_a_dead_pointer_local() {
        let src = "void f(P *p) {\n    void *e;\n    void *t;\n    e = alloc();\n    g(e);\n    t = p->m48;\n    if (t != NULL) {\n        h(t);\n    }\n    e = alloc();\n    g(e);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let kids: Vec<String> = res.iter().filter(|(f, _)| s(f) == "dead_local_reuse").map(|(_, t)| s(t)).collect();
        assert_eq!(kids.len(), 1, "{kids:?}");
        assert!(kids[0].contains("    e = p->m48;\n    if (e != NULL) {\n        h(e);"), "{}", kids[0]);
        assert!(!kids[0].contains("void *t;"), "{}", kids[0]);
    }

    #[test]
    fn never_takes_a_local_read_after_the_stretch() {
        let src = "void f(P *p) {\n    void *e;\n    void *t;\n    e = alloc();\n    t = p->m48;\n    if (t != NULL) {\n        h(t);\n    }\n    g(e);\n}\n";
        assert!(variants(&cs(src), &cs("f")).iter().all(|(f, _)| s(f) != "dead_local_reuse"));
    }

    #[test]
    fn reads_a_cast_global_through_a_base_local() {
        let src = "void f(P *p) {\n    u8 *t;\n    t = &((u8 *)&sEnemyCounts)[p->k + 1];\n    *t += 1;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let t = s(&res.iter().find(|(f, _)| s(f) == "symbol_base_local").unwrap().1);
        assert!(t.contains("    u8 *t;\n    u8 *enemycounts_base;\n    enemycounts_base = (u8 *)&sEnemyCounts;\n    t = &enemycounts_base[p->k + 1];"), "{t}");
    }

    #[test]
    fn also_sets_the_base_before_a_bare_scope() {
        let src = "void f(P *p) {\n    u8 *t;\n    g();\n    { s32 i = p->k + 1;\n      t = &((u8 *)&sEnemyCounts)[i]; }\n    *t += 1;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let kids: Vec<String> = res.iter().filter(|(f, _)| s(f) == "symbol_base_local").map(|(_, t)| s(t)).collect();
        assert_eq!(kids.len(), 2);
        assert!(kids[1].contains("    g();\n    enemycounts_base = (u8 *)&sEnemyCounts;\n    { s32 i = p->k + 1;\n      t = &enemycounts_base[i]; }"), "{}", kids[1]);
    }
}
