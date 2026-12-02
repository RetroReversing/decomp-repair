//! stored_field_call_argument: a local just stored to a field, passed to a later call, written as a read of that
//! field in the call's arguments:
//!
//! ```text
//! t = p->x - d;                        t = p->x - d;
//! q->y = t;                            q->y = t;
//! q->a = 0;                    ->      q->a = 0;
//! q->len = len(q->x >> 4, t >> 4);     q->len = len(q->x >> 4, q->y >> 4);
//! ```
//!
//! The target reloads the field for the argument (`lw $a1, 0x24($s0)` after the stores in between) instead of keeping
//! the local live across them. GCC 2.8.1's cse forgets the stored value at the stores through the same base in
//! between (a store through a varying address drops the other pointer-based memory equivalences), so the source's
//! field read stays a load, and the local's last use is the store, which changes its register. A 2011-instruction N64
//! player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) went 350 -> 185 with it (`vectorLength`'s second
//! argument). `stored_field_reread` takes the reads in later assignments, not call arguments. Offered for each call
//! within eight lines of the store that reads the local, when neither the local nor the field is written in between.
//! Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stored_field_call_argument";
const WINDOW: usize = 8;
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 182,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn word_at(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

/// `FIELD = t;` with FIELD a field access: (FIELD, t).
fn field_store(line: &str) -> Option<(&str, &str)> {
    let (lhs, rhs) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    let field = lhs.starts_with("M2C_FIELD(") || lhs.contains("->") || (lhs.contains('.') && !lhs.contains('('));
    (field && is_ident(rhs) && !lhs.contains(" = ")).then_some((lhs, rhs))
}

/// The argument spans (start, end) of each call `name(...)` on the line.
fn call_spans(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let mut spans = Vec::new();
    for (k, &c) in b.iter().enumerate() {
        if c != b'(' || k == 0 || !(b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_') {
            continue;
        }
        let start = line[..k].rfind(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).map(|s| s + 1).unwrap_or(0);
        let callee = &line[start..k];
        if !is_ident(callee) || matches!(callee, "if" | "while" | "for" | "switch" | "return" | "sizeof" | "M2C_FIELD") {
            continue;
        }
        let mut depth = 0;
        for (m, &d) in b.iter().enumerate().skip(k) {
            match d {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        spans.push((k + 1, m));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    spans
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let mut output = Vec::new();
    for (s, line) in clean.iter().enumerate() {
        let Some((field, t)) = field_store(line) else { continue };
        if lines[s].trim() != line.trim() {
            continue;
        }
        for k in s + 1..(s + 1 + WINDOW).min(clean.len()) {
            let l = clean[k];
            let tl = l.trim();
            if tl.contains('{') || tl.contains('}') || tl.ends_with(':') || lines[k] != l {
                break;
            }
            // the local or the field written here ends the window
            let lhs = tl.split_once(" = ").map(|(a, _)| a.trim()).unwrap_or("");
            let writes_local = lhs == t || word_at(tl, t).iter().any(|&at| {
                let rest = tl[at + t.len()..].trim_start();
                rest.starts_with("++") || rest.starts_with("--") || (rest.len() > 1 && rest[1..].starts_with('=') && "+-*/|&^".contains(&rest[..1]))
            });
            let uses: Vec<usize> = call_spans(l)
                .into_iter()
                .flat_map(|(a, b)| word_at(&l[a..b], t).into_iter().map(move |at| a + at))
                .collect();
            if !uses.is_empty() {
                let mut rewritten = l.to_string();
                for at in uses.iter().rev() {
                    rewritten.replace_range(*at..*at + t.len(), field);
                }
                let mut out: Vec<String> = lines.iter().map(|x| x.to_string()).collect();
                out[k] = rewritten;
                let mut child: Vec<char> = source[..part.opening + 1].to_vec();
                child.extend(out.join("\n").chars());
                child.extend(source[part.end - 1..].iter());
                output.push((cs(FAMILY), child));
            }
            if writes_local || lhs == field {
                break;
            }
        }
        if output.len() >= LIMIT {
            break;
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_field_call_argument.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn reads_the_stored_field_for_the_call() {
        let src = "void f(S *p, S *q, s32 d) {\n    s32 t;\n    t = p->x - d;\n    q->y = t;\n    q->a = 0;\n    q->len = len(q->x >> 4, t >> 4);\n}\n";
        let t = texts(src);
        assert_eq!(t, vec![src.replace("len(q->x >> 4, t >> 4)", "len(q->x >> 4, q->y >> 4)")]);
    }

    #[test]
    fn stops_where_the_local_or_field_is_written() {
        let src = "void f(S *p, S *q, s32 d) {\n    s32 t;\n    t = p->x - d;\n    q->y = t;\n    t += 1;\n    g(t);\n}\n";
        assert!(texts(src).is_empty());
        let src2 = "void f(S *p, S *q, s32 d) {\n    s32 t;\n    t = p->x - d;\n    q->y = t;\n    q->y = 0;\n    g(t);\n}\n";
        assert!(texts(src2).is_empty());
    }
}
