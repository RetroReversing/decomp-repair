//! Rust-only repair: a value just stored to a field, used again in a later computation, written as a read of that
//! field (`W(h,8) = n0; ... b = a + n0 * 0x58;` -> `b = a + W(h,8) * 0x58;`).
//!
//! Both read the same value, but GCC's CSE (2.8.1: every store through a varying address drops the memory
//! equivalences of other pointer-based fields) turns the field read into a load or a fresh copy of the stored
//! register, a pseudo of its own, where the variable spelling adds one more reference to the long-lived variable. Its
//! priority, and so which saved register it gets, moves with that reference: a 1,440-instruction SN GCC 2.8.1 N64
//! byte-swapping loader kept its record counts in $s0/$s2 and copied them (`move $v1, $s0`) for the record-size
//! multiplies only when the multiplies read the header fields (1175 -> 925 with both, 985 with one). Offered for
//! each later top-level assignment to a local that reads the variable, and once with every such read rewritten,
//! when neither the variable nor the field is written in between. Proposals; the byte judge decides.
//!
//! Also the overwrite form: a field stored from a temporary and later rewritten from it (`F = t; ...; F = t * k;`),
//! written as an update of the field (`F = F * k;`), at any depth (a search's fences and labels around the later
//! store), once per temporary and once with every one; and that last child again with the search's `do { } while (0)`
//! fences opened (`scaffold_strip::unfence`). A 64-instruction N64 vector add-and-scale (SN GCC 2.8.1, `-O2`) stored
//! three sums, then scaled each with `p->x *= K`: cse turns the read-back into a copy of the sum's register
//! (`mov.d $f8, $f0; mul.d $f8, $f8, $f6`), which the temporary's spelling never gives (1175), and a fence the search
//! had left around the third scale kept its multiply below the stores (60); both together are the target (0).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_field_reread",
    families: &["stored_field_reread"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "stored_field_reread";
const LIMIT: usize = 8;

fn ok(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn word_at(s: &str, i: usize, w: &str) -> bool {
    let b = s.as_bytes();
    s[i..].starts_with(w) && (i == 0 || !ok(b[i - 1])) && (i + w.len() >= b.len() || !ok(b[i + w.len()]))
}

fn positions(s: &str, w: &str) -> Vec<usize> {
    (0..s.len()).filter(|&i| s.is_char_boundary(i) && word_at(s, i, w)).collect()
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_') && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// `lhs = rhs;` split at the top-level `=` (not `==`, `<=`, `+=` ...).
fn assignment(t: &str) -> Option<(&str, &str)> {
    let t = t.strip_suffix(';')?;
    let b = t.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
                if next == b'=' || b"=!<>+-*/%&|^".contains(&prev) {
                    return None;
                }
                return Some((t[..i].trim(), t[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

/// Whether the line assigns or steps `name`, or calls something: either may leave a field that names it holding
/// something else.
fn disturbs(line: &str, field: &str) -> bool {
    let chars = cs(line);
    let call = super::pattern_repairs::re(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof|M2C_\w+)\b)[A-Za-z_]\w*\s*\(|\)\s*\(\s*\)");
    // a macro that reads the field is a call by its looks
    let named = field.split('(').next().unwrap_or("").trim();
    let calls = call.find_all(&chars).iter().any(|m| {
        let found: String = chars[m[0].unwrap()..m[1].unwrap()].iter().collect();
        named.is_empty() || found.trim_end_matches('(').trim() != named
    });
    calls || field.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| is_ident(w)).any(|w| {
        positions(line, w).iter().any(|&i| {
            let after = line[i + w.len()..].trim_start();
            after.starts_with("++") || after.starts_with("--") || line[..i].trim_end().ends_with("++")
                || assigns(after)
        })
    })
}

/// `x = f(a, b);`: a local set from one call and nothing else.
fn only_call(line: &str) -> bool {
    let shape = super::pattern_repairs::re(r"\s*[A-Za-z_]\w*\s*=\s*(?:\(\s*[\w ]+\**\s*\)\s*)?[A-Za-z_]\w*\s*\([^()]*(?:\([^()]*\)[^()]*)*\)\s*;$");
    let call = super::pattern_repairs::re(r"(?<![\w.>])(?!M2C_\w+\b)[A-Za-z_]\w*\s*\(");
    let chars = cs(line);
    shape.match_at(&chars, 0).is_some() && call.find_all(&chars).len() == 1
}

fn assigns(after: &str) -> bool {
    let op = after.trim_start_matches(|c| "+-*/%&|^<>".contains(c));
    op.starts_with('=') && !op.starts_with("==") && !after.starts_with("<=") && !after.starts_with(">=")
}

fn is_field(lhs: &str) -> bool {
    !is_ident(lhs) && (lhs.contains('(') || lhs.contains('[') || lhs.contains("->") || lhs.starts_with('*'))
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut depth = 0i32;
    let mut dep = Vec::new();
    for l in &lines {
        dep.push(depth);
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
    }
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for s in 0..lines.len() {
        if dep[s] != 1 {
            continue;
        }
        let Some((lhs, v)) = assignment(lines[s].trim()) else { continue };
        if !is_field(lhs) || !is_ident(v) || seen.iter().any(|x| x == v) {
            continue;
        }
        seen.push(v.to_string());
        let mut uses: Vec<usize> = Vec::new();
        for u in s + 1..lines.len() {
            let l = lines[u].trim();
            if dep[u] != 1 || l.contains('{') || l.contains('}') {
                break;
            }
            if disturbs(l, lhs) {
                // the arguments of the line's one call are read before it runs
                if l.matches(v).count() > 0 && only_call(l) {
                    uses.push(u);
                }
                break;
            }
            let Some((dst, rhs)) = assignment(l) else { continue };
            if dst == v || dst == lhs || dst.contains(v) && !is_ident(dst) {
                break;
            }
            if l.contains(&format!("{v}++")) || l.contains(&format!("{v} +=")) || l.contains(&format!("{v} -=")) {
                break;
            }
            if is_ident(dst) && !positions(rhs, v).is_empty() && rhs != v {
                uses.push(u);
            }
        }
        let rewrite = |chosen: &[usize]| -> String {
            let mut new = lines.clone();
            for &u in chosen {
                let l = &new[u];
                let eq = l.find('=').unwrap();
                let mut tail = String::new();
                let r = &l[eq..];
                let mut i = 0;
                while i < r.len() {
                    if r.is_char_boundary(i) && word_at(r, i, v) {
                        tail.push_str(lhs);
                        i += v.len();
                    } else {
                        let ch = r[i..].chars().next().unwrap();
                        tail.push(ch);
                        i += ch.len_utf8();
                    }
                }
                new[u] = format!("{}{}", &l[..eq], tail);
            }
            new.join("\n")
        };
        for &u in &uses {
            out.push((cs(FAMILY), cs(&rewrite(&[u]))));
        }
        if uses.len() > 1 {
            out.push((cs(FAMILY), cs(&rewrite(&uses))));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    // one child with every variable's reads rewritten together (the loader needed two variables at once)
    let mut all = text.clone();
    let mut any = 0;
    for (_, child) in out.iter() {
        let c: String = child.iter().collect();
        if c.lines().count() == all.lines().count() {
            let merged: Vec<String> = all
                .split('\n')
                .zip(c.split('\n'))
                .zip(text.split('\n'))
                .map(|((a, b), o)| if b != o { b.to_string() } else { a.to_string() })
                .collect();
            all = merged.join("\n");
            any += 1;
        }
    }
    if any > 1 && !out.iter().any(|(_, c)| c.iter().collect::<String>() == all) {
        out.push((cs(FAMILY), cs(&all)));
    }
    out.truncate(LIMIT + 1);
    out.extend(overwrites(&text, _name));
    out
}

/// `F = t;` at the top level, then later one-line statements `F = <expr reading t>;` (any depth), with neither `t`
/// nor `F` assigned otherwise in between: each read of `t` there becomes `F`.
fn overwrites(text: &str, name: &[char]) -> Vec<(Text, Text)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut depth = 0i32;
    let mut dep = Vec::new();
    for l in &lines {
        dep.push(depth);
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
    }
    let mut edits: Vec<Vec<(usize, String)>> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for s in 0..lines.len() {
        if dep[s] != 1 {
            continue;
        }
        let Some((lhs, v)) = assignment(lines[s].trim()) else { continue };
        if !is_field(lhs) || !is_ident(v) || seen.iter().any(|x| x == v) {
            continue;
        }
        seen.push(v.to_string());
        let mut mine = Vec::new();
        for u in s + 1..lines.len() {
            // the statement itself, with any braces of a search's scaffolding around it on the same line
            let mut core = lines[u].trim();
            loop {
                let next = core.trim_start_matches(|c| c == '{' || c == ' ');
                let next = next.strip_prefix("do ").or_else(|| next.strip_prefix("do{")).unwrap_or(next);
                if next == core {
                    break;
                }
                core = next;
            }
            if disturbs(lines[u], lhs) {
                break;
            }
            let core = match core.find(';') {
                Some(i) => &core[..=i],
                None => continue,
            };
            let Some((dst, rhs)) = assignment(core) else {
                if positions(lines[u], v).iter().any(|&i| lines[u][i + v.len()..].trim_start().starts_with("++")
                    || lines[u][i + v.len()..].trim_start().starts_with("--")) {
                    break;
                }
                continue;
            };
            if dst == v || dst.contains(v) && !is_ident(dst) {
                break;
            }
            if dst == lhs {
                if !positions(rhs, v).is_empty() && rhs != v {
                    let at = lines[u].find(core).unwrap() + core.find('=').unwrap();
                    let mut new = lines[u][..at].to_string();
                    let r = &lines[u][at..];
                    let mut i = 0;
                    while i < r.len() {
                        if r.is_char_boundary(i) && word_at(r, i, v) {
                            new.push_str(lhs);
                            i += v.len();
                        } else {
                            let ch = r[i..].chars().next().unwrap();
                            new.push(ch);
                            i += ch.len_utf8();
                        }
                    }
                    mine.push((u, new));
                }
                break;
            }
        }
        if !mine.is_empty() {
            edits.push(mine);
        }
    }
    let apply = |sets: &[&Vec<(usize, String)>]| -> String {
        let mut new: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for set in sets {
            for (u, l) in set.iter() {
                new[*u] = l.clone();
            }
        }
        new.join("\n")
    };
    let mut out = Vec::new();
    for e in edits.iter().take(LIMIT) {
        out.push((cs(FAMILY), cs(&apply(&[e]))));
    }
    if edits.is_empty() {
        return out;
    }
    let all = apply(&edits.iter().collect::<Vec<_>>());
    if edits.len() > 1 {
        out.push((cs(FAMILY), cs(&all)));
    }
    if let Some(open) = super::scaffold_strip::unfence(&cs(&all), name) {
        if open.iter().collect::<String>() != all {
            out.push((cs(FAMILY), open));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stored_field_reread.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void func(u8 *h) {\n    u32 n0, n1;\n    u8 *a, *b, *c;\n    n0 = swap(W(h,8));\n    n1 = swap(W(h,0xC));\n    W(h,8) = n0;\n    W(h,0xC) = n1;\n    W(h,0x10) = n0;\n    a = h + 0x20;\n    b = a + n0 * 0x58;\n    c = b + n1 * 0x58;\n    if (n0) {\n        g(n0);\n    }\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn reads_the_stored_field_back() {
        let found = children(SOURCE);
        assert!(found.iter().any(|c| c.contains("    b = a + W(h,8) * 0x58;\n    c = b + n1 * 0x58;")));
        assert!(found.iter().any(|c| c.contains("    b = a + n0 * 0x58;\n    c = b + W(h,0xC) * 0x58;")));
        assert!(found.iter().any(|c| c.contains("    b = a + W(h,8) * 0x58;\n    c = b + W(h,0xC) * 0x58;")));
        // the loop test and the other stores keep the variable
        assert!(found.iter().all(|c| c.contains("W(h,0x10) = n0;") && c.contains("if (n0) {")));
    }

    const SCALE: &str = "void func(void *a, void *b, void *c) {\n    f64 t0;\n    f64 t1;\n    t0 = F(a, 0) + F(b, 0);\n    F(c, 0) = t0;\n    t1 = F(a, 8) + F(b, 8);\n    F(c, 8) = t1;\n    F(c, 0) = (f64) (t0 * K);\n    lbl:\n    {\n g = c;\n    }\n    do { do { F(c, 8) = (f64) (t1 * K); } while (0); } while (0);\n}\n";

    #[test]
    fn leaves_a_field_whose_base_moved_or_that_a_call_may_write() {
        let src = |between: &str| format!("void func(void) {{\n    W(g,4) = n;\n    {between}\n    a = n + 1;\n}}\n");
        assert!(!children(&src("m = 2;")).is_empty());
        assert!(!children(&src("x = go(n);")).is_empty());
        for between in ["g = g + 8;", "g++;", "go(a);"] {
            assert!(children(&src(between)).is_empty(), "{between}");
        }
    }

    #[test]
    fn overwrite_reads_the_field_back_and_opens_fences() {
        let found = children(SCALE);
        assert!(found.iter().any(|c| c.contains("F(c, 0) = (f64) (F(c, 0) * K);") && c.contains("(t1 * K)")));
        assert!(found.iter().any(|c| c.contains("F(c, 8) = (f64) (F(c, 8) * K);") && c.contains("(t0 * K)")));
        let both = "F(c, 0) = (f64) (F(c, 0) * K);";
        assert!(found.iter().any(|c| c.contains(both) && c.contains("do { do { F(c, 8) = (f64) (F(c, 8) * K); } while (0); } while (0);")));
        assert!(found.iter().any(|c| c.contains(both) && c.contains("(F(c, 8) * K)") && !c.contains("while (0)")));
        // the stores of the sums keep the temporaries
        assert!(found.iter().all(|c| c.contains("F(c, 0) = t0;") && c.contains("F(c, 8) = t1;")));
    }

    #[test]
    fn no_overwrite_after_the_field_changes() {
        let changed = SCALE.replace("    F(c, 0) = (f64) (t0 * K);\n", "    F(c, 0) = 1.0;\n    F(c, 0) = (f64) (t0 * K);\n");
        assert!(!children(&changed).iter().any(|c| c.contains("(F(c, 0) * K)")));
    }

    #[test]
    fn not_after_the_variable_changes() {
        let changed = SOURCE.replace("    a = h + 0x20;\n", "    n0 = 3;\n    n1 = 4;\n    a = h + 0x20;\n");
        assert!(children(&changed).is_empty());
    }
}
