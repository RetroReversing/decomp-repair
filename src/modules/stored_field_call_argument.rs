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
//!
//! The call may stand in a one-line scope of its own (`do { f(s, t); } while (0);`, `{ f(s, t); }`), which searches add
//! around calls: the read is offered inside the scope and with the scope opened. When the local is a call's result,
//! assigned on the line before the store and read nowhere after, the store also takes the result itself:
//!
//! ```text
//! t = sum(a, n);
//! p->sum = t;                          p->sum = sum(a, n);
//! p->next = 0;                  ->     p->next = 0;
//! do { log(s, t); } while (0);         log(s, p->sum);
//! ```
//!
//! A 64-instruction N64 list append (SN GCC 2.7.2 build 0006, `-G0 -mips3 -O2`; the target has `sw $v0, 0xc($s0);
//! move $a1, $v0` after the call) scored 200 with the fence, 215 with the fence opened, 180 with the store and the read
//! rewritten inside the fence, 10 with the read alone and no fence, and 0 with all three. The local had held another
//! value earlier in the function, so keeping it cost two registers there.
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

/// The one statement of a one-line scope: `{ f(t); }` or `do { f(t); } while (0);`.
fn scope_statement(line: &str) -> Option<&str> {
    let text = line.trim();
    let inner = match text.strip_prefix("do ") {
        Some(rest) => rest.trim_start().strip_prefix('{')?.strip_suffix("} while (0);")?,
        None => text.strip_prefix('{')?.strip_suffix('}')?,
    }
    .trim();
    let one = inner.ends_with(';') && inner.matches(';').count() == 1 && !inner.contains(['{', '}']);
    one.then_some(inner)
}

/// Whether line `at` stands in a loop of the body (a brace block a `for`, `while` or `do` opens; a `goto` may make one).
fn in_loop(clean: &[&str], at: usize) -> bool {
    let word = |l: &str, w: &str| !word_at(l, w).is_empty();
    if clean.iter().any(|l| word(l, "goto")) {
        return true;
    }
    let mut depth = 0;
    for k in (0..at).rev() {
        for c in clean[k].chars().rev() {
            match c {
                '}' => depth += 1,
                '{' if depth > 0 => depth -= 1,
                '{' => {
                    // the opening line, or the header above a brace on a line of its own
                    let header = if clean[k].trim() == "{" && k > 0 { clean[k - 1] } else { clean[k] };
                    if ["for", "while", "do"].iter().any(|w| word(header, w)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// The call whose result line `store - 1` puts in `t`, when the store and the rewritten call at `user` are the last
/// reads of that value.
fn stored_result<'a>(clean: &[&'a str], store: usize, user: usize, t: &str) -> Option<&'a str> {
    let (lhs, rhs) = clean[store.checked_sub(1)?].trim().strip_suffix(';')?.split_once(" = ")?;
    let callee = &rhs[..rhs.find('(')?];
    let whole = call_spans(rhs).first().is_some_and(|&(a, b)| a == callee.len() + 1 && b + 1 == rhs.len());
    if lhs != t || !is_ident(callee) || !whole || !word_at(rhs, t).is_empty() {
        return None;
    }
    let read_later = clean.iter().enumerate().any(|(k, l)| k > store && k != user && !word_at(l, t).is_empty());
    let addressed = clean.iter().any(|l| word_at(l, t).iter().any(|&at| {
        let before = l[..at].trim_end();
        before.ends_with('&') && !before.ends_with("&&")
    }));
    (!read_later && !addressed && !in_loop(clean, store)).then_some(rhs)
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
    // The whole rewrites go first: a search that samples a family's first children (a repair chain under another
    // compiler's profile has some 200 compiles for every family) has to see them.
    let (mut whole, mut output) = (Vec::new(), Vec::new());
    for (s, line) in clean.iter().enumerate() {
        let Some((field, t)) = field_store(line) else { continue };
        if lines[s].trim() != line.trim() {
            continue;
        }
        for k in s + 1..(s + 1 + WINDOW).min(clean.len()) {
            let l = clean[k];
            let tl = l.trim();
            let scoped = scope_statement(l);
            if (scoped.is_none() && (tl.contains('{') || tl.contains('}'))) || tl.ends_with(':') || lines[k] != l {
                break;
            }
            // the local or the field written here ends the window
            let lhs = scoped.unwrap_or(tl).split_once(" = ").map(|(a, _)| a.trim()).unwrap_or("");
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
                let indent = &l[..l.len() - l.trim_start().len()];
                let opened = scope_statement(&rewritten).map(|inner| format!("{indent}{inner}"));
                // (a comment or a string on the call's line is blank in `clean`)
                let folded = if writes_local || s == 0 || lines[s - 1] != clean[s - 1] { None } else { stored_result(&clean, s, k, t) };
                for result in std::iter::once(None).chain(folded.map(Some)) {
                    for call in [opened.as_ref(), Some(&rewritten)].into_iter().flatten() {
                        let mut out: Vec<String> = lines.iter().map(|x| x.to_string()).collect();
                        out[k] = call.clone();
                        if let Some(value) = result {
                            let margin = &line[..line.len() - line.trim_start().len()];
                            out[s] = format!("{margin}{field} = {value};");
                            out.remove(s - 1);
                        }
                        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
                        child.extend(out.join("\n").chars());
                        child.extend(source[part.end - 1..].iter());
                        let children = if result.is_some() { &mut whole } else { &mut output };
                        children.push((cs(FAMILY), child));
                    }
                }
            }
            if writes_local || lhs == field {
                break;
            }
        }
        if whole.len() + output.len() >= LIMIT {
            break;
        }
    }
    whole.append(&mut output);
    whole.truncate(LIMIT);
    whole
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
    fn opens_the_scope_and_stores_the_call_result() {
        // the base address had the local first (an N64 list append, SN GCC 2.7.2)
        let src = "void f(s32 a, u32 n, s32 k) {\n    u32 v;\n    s32 *p;\n    v = (u32) (D_80023430);\n    p = k * 0x14 + (char *) v;\n    if (*p != 0) {\n        p = get();\n        v = sum(a, n);\n        M2C_FIELD(p, u32 *, 0xC) = v;\n        M2C_FIELD(p, s32 *, 0x10) = 0;\n        do { log(text, v); } while (0);\n        return;\n    }\n}\n";
        let t = texts(src);
        let read = src.replace("log(text, v)", "log(text, M2C_FIELD(p, u32 *, 0xC))");
        let open = |s: &str| s.replace("do { log", "log").replace("); } while (0);", ");");
        let fold = |s: &str| s.replace("        v = sum(a, n);\n", "").replace("0xC) = v;", "0xC) = sum(a, n);");
        assert_eq!(t, vec![open(&fold(&read)), fold(&read), open(&read), read]);
    }

    #[test]
    fn keeps_a_result_something_else_reads() {
        // read after the call, or in a loop that may come round to an earlier read: the local stays set
        for (head, tail) in [("", "    g = t;\n"), ("    while (k--) {\n    h(t);\n", "    }\n"), ("    h(&t);\n", "")] {
            let src = format!("void f(S *p, s32 k) {{\n    s32 t;\n{head}    t = sum(k);\n    p->y = t;\n    log(t);\n{tail}}}\n");
            assert_eq!(texts(&src), vec![src.replace("log(t)", "log(p->y)")], "{src}");
        }
    }

    #[test]
    fn stops_where_the_local_or_field_is_written() {
        let src = "void f(S *p, S *q, s32 d) {\n    s32 t;\n    t = p->x - d;\n    q->y = t;\n    t += 1;\n    g(t);\n}\n";
        assert!(texts(src).is_empty());
        let src2 = "void f(S *p, S *q, s32 d) {\n    s32 t;\n    t = p->x - d;\n    q->y = t;\n    q->y = 0;\n    g(t);\n}\n";
        assert!(texts(src2).is_empty());
    }
}
