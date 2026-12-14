//! fence_sum_offset_barrier: a `do { } while (0);` fence that computes an address `V = (T) (E + K);` (and maybe a
//! constant local `C = 1;`) ahead of a run of stores and a call, where the target computes the whole address first,
//! then the call's argument moves, then the constant and the stores.
//!
//! GCC 2.7.2's first scheduler (`sched.c`, `sched_analyze`) attaches a loop note to the next insn and makes that insn
//! depend on every earlier one, and every later insn depend on it (`reg_pending_sets_all`). The first insn after the
//! fence is therefore a barrier: whatever is emitted there stays first. With the whole sum inside the fence, the first
//! statement after it is a store, which then precedes the call's argument moves; the target has the last add of the
//! address (`addiu $v0, $v0, K`) there and the argument moves right after it. So the child:
//! - keeps the sum's variable part in the fence, `S = E;`, and writes `V = (T) (S + K);` as the first statement after
//!   it (the barrier the target has);
//! - moves the fence's constant locals (`C = LIT;`) after that line, where they no longer sit in the fence's block (a
//!   constant set inside the fence is ordered before the barrier, out of the target's place after the argument moves);
//! - and stores the constant before the address (`... = C;` moved before the first `... = V;`), so the stores keep the
//!   target's order once the address no longer leads.
//!
//! The three only pay off together (one 64-instruction KMC GCC 2.7.2 lookup with a tail of stores before a call:
//! 120 -> 0; each step alone left 120 to 215), so the combined child comes first; the partial ones follow for chains.
//! Which insn the loop note makes a barrier is read from sched.c (`sched_analyze`, its loop-note handling); that the
//! target's own source had such a fence is a hypothesis: the match only shows the same insn order.

use super::integer_repair_support::view;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fence_sum_offset_barrier",
    families: &["fence_sum_offset_barrier"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fence_sum_offset_barrier";
const LIMIT: usize = 6;

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch == '_' || ch.is_ascii_alphabetic()) && c.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

fn is_literal(s: &str) -> bool {
    let t = s.trim_end_matches(|c: char| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// The index of the `)` matching the `(` at `open`.
fn close_paren(s: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `(T) (E + K)` or `E + K`: `(cast, E, K)`, the cast with its parentheses (empty when none).
fn split_sum(rhs: &str) -> Option<(String, String, String)> {
    let r: Vec<char> = rhs.trim().chars().collect();
    let mut cast = String::new();
    let mut rest: Vec<char> = r.clone();
    if r.first() == Some(&'(') {
        let end = close_paren(&r, 0)?;
        let inner: String = r[1..end].iter().collect();
        let after: String = r[end + 1..].iter().collect();
        let typelike = !inner.trim().is_empty()
            && inner.chars().all(|c| c == '_' || c == '*' || c == ' ' || c.is_ascii_alphanumeric())
            && !after.trim().is_empty();
        if typelike {
            cast = format!("({})", inner.trim());
            rest = after.trim().chars().collect();
        }
    }
    if rest.first() == Some(&'(') && close_paren(&rest, 0) == Some(rest.len() - 1) {
        rest = rest[1..rest.len() - 1].to_vec();
    }
    let mut depth = 0i32;
    let mut plus = None;
    for (i, &c) in rest.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' if depth == 0 => plus = Some(i),
            _ => {}
        }
    }
    let plus = plus?;
    let e: String = rest[..plus].iter().collect::<String>().trim().to_string();
    let k: String = rest[plus + 1..].iter().collect::<String>().trim().to_string();
    if e.is_empty() || !is_literal(&k) {
        return None;
    }
    Some((cast, e, k))
}

/// The statement (from just after the previous `;`/`{`/`}`, through its `;`) whose text ends `= NAME;`, searched in
/// `text[from..until]`: `(start, end)`.
fn store_of(text: &[char], from: usize, until: usize, value: &str) -> Option<(usize, usize)> {
    let mut start = from;
    let mut i = from;
    while i < until {
        let c = text[i];
        if c == '{' || c == '}' {
            start = i + 1;
        } else if c == ';' {
            let stmt: String = text[start..i].iter().collect();
            let stmt = stmt.trim();
            if let Some(eq) = stmt.rfind('=') {
                let lhs = stmt[..eq].trim_end();
                let prev = lhs.chars().last();
                let rhs = stmt[eq + 1..].trim();
                if rhs == value && !matches!(prev, Some('=' | '!' | '<' | '>')) && lhs.contains(|c: char| c == '*' || c == '[' || c == '(' || c == '-') {
                    return Some((start, i + 1));
                }
            }
            start = i + 1;
        }
        i += 1;
    }
    None
}

fn fresh(source: &[char]) -> String {
    let text: String = source.iter().collect();
    let taken = |n: &str| {
        text.match_indices(n).any(|(at, _)| {
            let before = text[..at].chars().last();
            let after = text[at + n.len()..].chars().next();
            !matches!(before, Some(c) if c == '_' || c.is_ascii_alphanumeric()) && !matches!(after, Some(c) if c == '_' || c.is_ascii_alphanumeric())
        })
    };
    let mut name = "sum".to_string();
    let mut n = 2;
    while taken(&name) {
        name = format!("sum{n}");
        n += 1;
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let local = fresh(source);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut at = lo;
    while at + 2 < hi && out.len() < LIMIT {
        // `do {` with a brace-free body and `} while (0);`
        let is_do = clean[at] == 'd'
            && clean[at + 1] == 'o'
            && (at == 0 || !(clean[at - 1] == '_' || clean[at - 1].is_ascii_alphanumeric()))
            && !(clean[at + 2] == '_' || clean[at + 2].is_ascii_alphanumeric());
        if !is_do {
            at += 1;
            continue;
        }
        let mut j = at + 2;
        while j < hi && clean[j].is_whitespace() {
            j += 1;
        }
        if j >= hi || clean[j] != '{' {
            at += 1;
            continue;
        }
        let body_start = j + 1;
        let Some(rel) = clean[body_start..hi].iter().position(|&c| c == '{' || c == '}') else { break };
        let body_end = body_start + rel;
        if clean[body_end] != '}' {
            at = body_start;
            continue;
        }
        let tail: String = clean[body_end + 1..hi].iter().collect();
        let tail_trim = tail.trim_start();
        let skipped = tail.len() - tail_trim.len();
        let wlen = {
            let compact: String = tail_trim.chars().take(40).filter(|c| !c.is_whitespace()).collect();
            if !compact.starts_with("while(0);") {
                at = body_end;
                continue;
            }
            // length in chars of `while (0);` as written
            let mut n = 0;
            let mut seen = 0;
            for c in tail_trim.chars() {
                n += 1;
                if !c.is_whitespace() {
                    seen += 1;
                }
                if seen == 9 {
                    break;
                }
            }
            n
        };
        let fence_end = body_end + 1 + skipped + wlen; // just past `;`
        let body: String = source[body_start..body_end].iter().collect();
        let stmts: Vec<&str> = body.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        let mut sum: Option<(usize, String, String, String, String)> = None;
        let mut consts: Vec<(usize, String, String)> = vec![];
        for (k, st) in stmts.iter().enumerate() {
            let Some(eq) = st.find('=') else { continue };
            let lhs = st[..eq].trim();
            let rhs = st[eq + 1..].trim();
            if !is_ident(lhs) || rhs.starts_with('=') {
                continue;
            }
            if is_literal(rhs) {
                consts.push((k, lhs.to_string(), rhs.to_string()));
            } else if sum.is_none() {
                if let Some((cast, e, kk)) = split_sum(rhs) {
                    sum = Some((k, lhs.to_string(), cast, e, kk));
                }
            }
        }
        let Some((sk, var, cast, e, k)) = sum else {
            at = fence_end;
            continue;
        };
        let indent: String = {
            let line_start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            source[line_start..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
        };
        let indent = if indent.is_empty() { "    ".to_string() } else { indent };
        let assign = if cast.is_empty() { format!("{var} = {local} + {k};") } else { format!("{var} = {cast} ({local} + {k});") };
        for level in [3, 2, 1] {
            let moved: Vec<&(usize, String, String)> = if level >= 2 { consts.iter().collect() } else { vec![] };
            let mut inner: Vec<String> = vec![];
            for (n, st) in stmts.iter().enumerate() {
                if n == sk {
                    inner.push(format!("{local} = {e};"));
                } else if !moved.iter().any(|c| c.0 == n) {
                    inner.push(format!("{st};"));
                }
            }
            let mut after = format!("\n{indent}{assign}");
            for c in &moved {
                after.push_str(&format!("\n{indent}{} = {};", c.1, c.2));
            }
            let fence = format!("do {{ {} }} while (0);{after}", inner.join(" "));
            // the rest of the function after the fence, with the constant's store moved before the address's
            let rest: Vec<char> = source[fence_end..part.end.saturating_sub(1)].to_vec();
            let mut rest_text: Vec<char> = rest.clone();
            if level == 3 {
                let clean_rest: Vec<char> = clean[fence_end..part.end.saturating_sub(1)].to_vec();
                let Some(vs) = store_of(&clean_rest, 0, clean_rest.len(), &var) else { continue };
                let mut best: Option<(usize, usize)> = None;
                for c in &moved {
                    if let Some(cs) = store_of(&clean_rest, vs.1, clean_rest.len(), &c.1) {
                        best = Some(cs);
                        break;
                    }
                }
                let Some(cs) = best else { continue };
                let cstmt: String = rest[cs.0..cs.1].iter().collect::<String>().trim().to_string();
                let lead: String = rest[vs.0..vs.1].iter().take_while(|c| c.is_whitespace()).collect();
                let mut built: Vec<char> = rest[..vs.0].to_vec();
                built.extend(lead.chars());
                built.extend(cstmt.chars());
                built.extend(rest[vs.0..cs.0].iter());
                built.extend(rest[cs.1..].iter());
                rest_text = built;
            } else if level == 2 && moved.is_empty() {
                continue;
            }
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(format!("\n    s32 {local};").chars());
            child.extend(source[part.opening + 1..at].iter());
            child.extend(fence.chars());
            child.extend(rest_text.iter());
            child.extend(source[part.end.saturating_sub(1)..].iter());
            out.push((FAMILY.chars().collect(), child));
        }
        at = fence_end;
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_sum_offset_barrier.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::variants;

    const SOURCE: &str = "void f(void *arg0, void *arg1, s32 i) {
    { void *p; s32 one; do { p = (void *) (((i * 4 + i) * 0x10) + (s32)arg0 + 0x168A); one = 1; } while (0);
    M2C_FIELD(arg0, void **, 0) = p;
    M2C_FIELD(arg0, s32 *, 8) = one; }
    M2C_FIELD(arg0, s32 *, 4) = 8;
    g(arg1, 2);
}
";

    fn run(source: &str) -> Vec<String> {
        let s: Vec<char> = source.chars().collect();
        variants(&s, &"f".chars().collect::<Vec<_>>()).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn combined_child_splits_the_sum_moves_the_constant_and_orders_the_stores() {
        let children = run(SOURCE);
        assert_eq!(children.len(), 3);
        let first = &children[0];
        assert!(first.contains("s32 sum;"), "{first}");
        assert!(first.contains("do { sum = ((i * 4 + i) * 0x10) + (s32)arg0; } while (0);\n    p = (void *) (sum + 0x168A);\n    one = 1;"), "{first}");
        let c = first.find("M2C_FIELD(arg0, s32 *, 8) = one;").unwrap();
        let v = first.find("M2C_FIELD(arg0, void **, 0) = p;").unwrap();
        assert!(c < v, "{first}");
        assert!(first.contains("M2C_FIELD(arg0, s32 *, 4) = 8;\n    g(arg1, 2);"), "{first}");
        // the partial children keep the store order
        let last = &children[2];
        assert!(last.contains("do { sum = ((i * 4 + i) * 0x10) + (s32)arg0; one = 1; } while (0);\n    p = (void *) (sum + 0x168A);"), "{last}");
    }

    #[test]
    fn fence_without_an_offset_sum_has_no_child() {
        assert!(run("void f(s32 *a) {\n    s32 x;\n    do { x = a[1]; } while (0);\n    a[0] = x;\n}\n").is_empty());
    }

    #[test]
    fn registry_runs_it() {
        use crate::registry::{self, Context};
        let context = Context::new(SOURCE, "f");
        assert!(!registry::run("fence_sum_offset_barrier", &context).unwrap().is_empty());
    }
}
