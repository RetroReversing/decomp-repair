//! A value that reads a field just stored, computed into a temporary right after that store.
//!
//! `p->x = A; p->y = B; p->z = C; q->a = K; q->b = p->x + 51.2f + g;` reads `p->x` back after three
//! more stores. GCC 2.7.2 keeps the read where it is written, so the stores to `p->y`/`p->z` come
//! first. When the original computed the sum on the line after the store
//! (`p->x = A; t = p->x + 51.2f + g; p->y = B; ...; q->b = t;`), the read-back and the load of `g`
//! are scheduled between the stores instead. A race-car task body (790 instructions, KMC GCC 2.7.2
//! -O2) had this in its finish loop: moving the sum up to the store it reads took the score from
//! 1667 to 917. No family moved a computation that reads a stored field up to that store; the
//! statement-reorder families only swap whole statements, and moving the store of `q->b` itself up
//! is a different program order for the stores.
//!
//! The child opens a block at the line after the store, declares the temporary with `__typeof__` of
//! the destination (no type guessing), and closes the block after the rewritten assignment, so the
//! lines in between keep their scope. It only fires when the lines in between are plain
//! assignments that write none of the names the moved expression reads, and the expression has no
//! call, increment or assignment of its own.

use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_field_reread_temp",
    families: &["stored_field_reread_temp"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stored_field_reread_temp";
const LIMIT: usize = 8;
const WINDOW: usize = 6;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `lhs = rhs;` on one line, with a single top-level `=` (not `==`, `<=`, `+=`, ...).
fn split_assign(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    let b = body.as_bytes();
    let mut at = None;
    for i in 0..b.len() {
        if b[i] == b'=' {
            let prev = if i > 0 { b[i - 1] } else { b' ' };
            let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
            if next == b'=' || b"=!<>+-*/%&|^".contains(&prev) {
                return None;
            }
            if at.is_some() {
                return None;
            }
            at = Some(i);
        }
    }
    let i = at?;
    let (l, r) = (body[..i].trim(), body[i + 1..].trim());
    if l.is_empty() || r.is_empty() || l.contains(['(', '{', '}', ' ']) && !l.starts_with('*') {
        return None;
    }
    Some((l, r))
}

/// Base names an lvalue writes (`p->a.b` writes through `p`; `x` writes `x`).
fn root(lhs: &str) -> String {
    lhs.trim_start_matches(['*', '(']).chars().take_while(|c| is_ident(*c)).collect()
}

fn idents(expr: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in expr.chars().chain(std::iter::once(' ')) {
        if is_ident(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            if !cur.chars().next().unwrap().is_ascii_digit() {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    out
}

/// `(family, child)` for each assignment whose value reads a field stored a few lines above it.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = vec![];
    for i in 0..lines.len() {
        let Some((stored, _)) = split_assign(lines[i]) else { continue };
        if !stored.contains("->") && !stored.contains('.') {
            continue;
        }
        for j in i + 2..(i + 2 + WINDOW).min(lines.len()) {
            let Some((dst, expr)) = split_assign(lines[j]) else { break };
            if dst == stored || !expr.contains(stored) || expr.contains(['(', '?']) || expr.contains("++") || expr.contains("--") {
                continue;
            }
            // Only plain assignments in between, none of them writing a name the value reads.
            let reads = idents(expr);
            let between_ok = (i + 1..j).all(|k| match split_assign(lines[k]) {
                Some((l, _)) => {
                    let plain = l.chars().all(is_ident);
                    !(plain && reads.contains(&root(l))) && l != stored && !expr.contains(l)
                }
                None => false,
            });
            if !between_ok {
                break;
            }
            let indent: String = lines[i + 1].chars().take_while(|c| c.is_whitespace()).collect();
            let temp = format!("__reread{i}");
            let mut child: Vec<String> = lines[..i + 1].iter().map(|s| s.to_string()).collect();
            child.push(format!("{indent}{{ __typeof__({dst}) {temp} = {expr};"));
            child.extend(lines[i + 1..j].iter().map(|s| s.to_string()));
            child.push(format!("{indent}{dst} = {temp}; }}"));
            child.extend(lines[j + 1..].iter().map(|s| s.to_string()));
            out.push((FAMILY.chars().collect(), child.join("\n").chars().collect()));
            if out.len() >= LIMIT {
                return out;
            }
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_field_reread_temp.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        let c: Vec<char> = src.chars().collect();
        variants(&c, &['f']).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn moves_the_read_back_up_to_its_store() {
        let src = "void f(P *p, Q *q) {\n    p->x = g.x;\n    p->y = g.y;\n    q->b = 1.0f;\n    q->a = p->x + 51.2f + h;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    p->x = g.x;\n    { __typeof__(q->a) __reread1 = p->x + 51.2f + h;\n    p->y = g.y;"));
        assert!(out[0].contains("    q->a = __reread1; }\n}"));
    }

    #[test]
    fn leaves_it_when_a_line_between_writes_what_it_reads() {
        assert!(run("void f(P *p) {\n    p->x = 1;\n    h = 2;\n    p->y = p->x + h;\n}\n").is_empty());
        assert!(run("void f(P *p) {\n    p->x = 1;\n    g(p);\n    p->y = p->x + h;\n}\n").is_empty());
    }

    #[test]
    fn leaves_calls_and_adjacent_reads() {
        assert!(run("void f(P *p) {\n    p->x = 1;\n    p->z = 3;\n    p->y = k(p->x);\n}\n").is_empty());
        assert!(run("void f(P *p) {\n    p->x = 1;\n    p->y = p->x + 2;\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers_its_name() {
        assert!(dispatch("stored_field_reread_temp.variants", &["void f(void) {}", "f"]).is_some());
        assert!(dispatch("other.variants", &["", ""]).is_none());
    }
}
