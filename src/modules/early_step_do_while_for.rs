//! Rust-only repair: a counted `do { } while` whose counter steps early in the body, written as the `for` loop it
//! came from, with the step moved to the loop's step and the one-shot fences inside the body opened.
//!
//! ```text
//! do { i = 0; } while (0);                   for (i = 0; i < 8; i++)
//! do {                                       {
//!     t = i * 24;                                t = i * 24;
//!     i += 1;                         ->         {
//!     do {                                           if (a[t] != 0 && b[t] == k) { ...; n += 1; }
//!         if (a[t] != 0 && b[t] == k) { ...; }   }
//!     } while (0);                           }
//! } while (i < 8);
//! ```
//!
//! The program is the same: the counter is read only before its step, the start is below the bound so the `for`
//! loop's first test always passes, and a one-shot `do { } while (0)` runs its body once. What changes is the RTL GCC
//! 2.7.2 builds: a `for` loop is expanded with its exit test at the top and rotated by `jump.c`, the step at the
//! continue label, and that layout (with no loop note between the body's guards) left the second guard's branch of
//! an N64 gather loop (SN GCC 2.7.2 `-O1`) with the empty delay slot the game has, where the `do` form let `reorg.c`
//! steal the next block's first shift into it (100 -> 0 on a 79-instruction gather-and-sort). Neither edit helps
//! alone: the `for` form with the fences kept scored 415, the fences opened in the `do` form 210. So the second child
//! is the combination, as one step. Why the `for` layout stops the steal is a hypothesis (reorg's own-thread and
//! liveness tests around the loop's notes), not traced pass by pass.
//!
//! Sites: a `do` unit whose condition is `V < E`, `V <= E`, `V != E` or a two-argument call `f(V, E)` of an inline
//! helper in the file that returns `a < b`, where the unit before it sets `V` to an integer literal below `E` (an
//! integer literal too), plainly or in a one-shot fence, and the body steps `V` once (`V += 1;`, `V++;`, `++V;`,
//! `V = V + 1;`) at its top level or in plain nested braces, with `V` named nowhere after the step and assigned
//! nowhere else in the body. Two children per site: the `for` loop alone, and the `for` loop with the body's one-shot
//! fences opened and its empty statements dropped.
use super::arm_flow_kit::{keyword_at, line_indent, matching, skip_ws, units};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "early_step_do_while_for",
    families: &["early_step_do_while_for"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "early_step_do_while_for";
const LIMIT: usize = 12;

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn text(clean: &[char], a: usize, b: usize) -> String {
    clean[a..b].iter().collect()
}

/// Strip redundant outer parentheses.
fn unparen(s: &str) -> &str {
    let mut s = s.trim();
    while s.starts_with('(') && s.ends_with(')') {
        let inner = &s[1..s.len() - 1];
        let mut depth = 0i32;
        let mut ok = true;
        for c in inner.chars() {
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
                if depth < 0 {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || depth != 0 {
            break;
        }
        s = inner.trim();
    }
    s
}

fn is_word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_id) && !s.chars().next().unwrap().is_ascii_digit()
}

fn literal(s: &str) -> Option<i64> {
    let s = unparen(s).trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i64::from_str_radix(h, 16).ok();
    }
    s.parse().ok()
}

/// Positions where the word `w` occurs in `clean[lo..hi]`.
fn mentions(clean: &[char], lo: usize, hi: usize, w: &str) -> Vec<usize> {
    let w: Vec<char> = w.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if clean[i..i + w.len()] == w[..] && (i == 0 || !is_id(clean[i - 1])) && (i + w.len() >= clean.len() || !is_id(clean[i + w.len()])) {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// An inline helper `f(T a, T b) { return a < b; }` defined in the file.
fn less_helper(clean: &[char], f: &str) -> bool {
    let all: String = clean.iter().collect();
    let mut from = 0;
    while let Some(k) = all[from..].find(f) {
        let at = from + k;
        from = at + f.len();
        if at > 0 && all[..at].chars().last().is_some_and(is_id) {
            continue;
        }
        let rest = &all[at + f.len()..];
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('(') else { continue };
        let Some(close) = rest.find(')') else { continue };
        let params: Vec<&str> = rest[..close].split(',').collect();
        if params.len() != 2 {
            continue;
        }
        let names: Vec<&str> = params.iter().filter_map(|p| p.split_whitespace().last()).collect();
        if names.len() != 2 || !is_word(names[0]) || !is_word(names[1]) {
            continue;
        }
        let body = rest[close + 1..].trim_start();
        let Some(body) = body.strip_prefix('{') else { continue };
        let Some(end) = body.find('}') else { continue };
        let stmt: String = body[..end].split_whitespace().collect::<Vec<_>>().join(" ");
        if stmt == format!("return {} < {};", names[0], names[1]) {
            return true;
        }
    }
    false
}

/// The loop condition `V op E` for counter `v`: the operator and the bound's text.
fn condition(clean: &[char], cond: &str, v: &str) -> Option<(&'static str, String)> {
    let c = unparen(cond);
    for op in ["<=", "!=", "<"] {
        if let Some((l, r)) = c.split_once(op) {
            if op == "<" && (r.starts_with('=') || r.starts_with('<') || l.ends_with('<')) {
                continue;
            }
            if unparen(l) == v {
                return Some((op, unparen(r).to_string()));
            }
            return None;
        }
    }
    // f(V, E) with an inline `return a < b;` helper
    let open = c.find('(')?;
    let f = c[..open].trim();
    if !is_word(f) || !c.ends_with(')') {
        return None;
    }
    let args: Vec<&str> = c[open + 1..c.len() - 1].split(',').collect();
    if args.len() != 2 || unparen(args[0]) != v || !less_helper(clean, f) {
        return None;
    }
    Some(("<", unparen(args[1]).to_string()))
}

/// The counter's start from the unit before the loop: `V = K;` or `do { V = K; } while (0);`.
fn start(clean: &[char], a: usize, b: usize) -> Option<(String, String)> {
    let mut s = text(clean, a, b);
    s = s.trim().to_string();
    if let Some(inner) = s.strip_prefix("do") {
        let inner = inner.trim();
        let inner = inner.strip_suffix(';')?.trim();
        let inner = inner.strip_suffix(')')?.trim_end();
        let inner = inner.strip_suffix('0')?.trim_end();
        let inner = inner.strip_suffix('(')?.trim_end();
        let inner = inner.strip_suffix("while")?.trim_end();
        let inner = inner.strip_prefix('{')?.strip_suffix('}')?.trim();
        s = inner.to_string();
    }
    let body = s.strip_suffix(';')?;
    if body.contains(';') {
        return None;
    }
    let (n, k) = body.split_once('=')?;
    let (n, k) = (n.trim(), k.trim());
    if !is_word(n) || k.starts_with('=') || literal(k).is_none() {
        return None;
    }
    Some((n.to_string(), k.to_string()))
}

fn is_step(s: &str, v: &str) -> bool {
    let t: String = s.split_whitespace().collect();
    t == format!("{v}+=1;") || t == format!("{v}++;") || t == format!("++{v};") || t == format!("{v}={v}+1;")
}

/// The step unit in the block `clean[lo..hi]` (an inner `{`), descending into plain nested braces only.
fn find_step(clean: &[char], lo: usize, hi: usize, v: &str) -> Option<(usize, usize)> {
    for (a, b) in units(clean, lo, hi)? {
        if clean[a] == '{' {
            if let Some(s) = find_step(clean, a + 1, b - 1, v) {
                return Some(s);
            }
        } else if is_step(&text(clean, a, b), v) {
            return Some((a, b));
        }
    }
    None
}

/// Whether `v` is assigned (or its address taken) at `p` in `clean`.
fn written_at(clean: &[char], p: usize, v: &str) -> bool {
    let after = skip_ws(clean, p + v.chars().count());
    let next: String = clean[after..(after + 2).min(clean.len())].iter().collect();
    if next.starts_with('=') && !next.starts_with("==") {
        return true;
    }
    if ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "%=", "++", "--", "<<", ">>"].iter().any(|o| next.starts_with(o)) {
        if next == "<<" || next == ">>" {
            let n3: String = clean[after..(after + 3).min(clean.len())].iter().collect();
            return n3.ends_with('=');
        }
        return true;
    }
    let mut q = p;
    while q > 0 && clean[q - 1].is_whitespace() {
        q -= 1;
    }
    q >= 2 && (clean[q - 2..q] == ['+', '+'] || clean[q - 2..q] == ['-', '-']) || (q >= 1 && clean[q - 1] == '&' && (q < 2 || clean[q - 2] != '&'))
}

/// Edits that open the one-shot fences (`do { ... } while (0);`) and drop the empty statements in `clean[lo..hi]`.
fn open_fences(clean: &[char], lo: usize, hi: usize, out: &mut Vec<Edit>) {
    let Some(list) = units(clean, lo, hi) else { return };
    for (a, b) in list {
        if clean[a] == ';' && b == a + 1 {
            out.push((a, b, vec![]));
        } else if clean[a] == '{' {
            open_fences(clean, a + 1, b - 1, out);
        } else if keyword_at(clean, a, "do") {
            let o = skip_ws(clean, a + 2);
            if clean.get(o) != Some(&'{') {
                continue;
            }
            let Some(c) = matching(clean, o) else { continue };
            let tail: String = clean[c + 1..b].iter().filter(|ch| !ch.is_whitespace()).collect();
            if tail != "while(0);" {
                continue;
            }
            out.push((a, o, vec![]));
            out.push((c + 1, b, vec![]));
            open_fences(clean, o + 1, c, out);
        } else if keyword_at(clean, a, "if") {
            // the bodies of an `if` (and `else`) are blocks of their own
            let p = skip_ws(clean, a + 2);
            if let Some(pc) = matching(clean, p) {
                let o = skip_ws(clean, pc + 1);
                if clean.get(o) == Some(&'{') {
                    if let Some(c) = matching(clean, o) {
                        open_fences(clean, o + 1, c, out);
                    }
                }
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let open = part.opening;
    let Some(close) = matching(clean, open) else { return vec![] };
    let mut out = vec![];
    for o in open..close {
        if clean[o] != '{' {
            continue;
        }
        let Some(c) = matching(clean, o) else { continue };
        let Some(list) = units(clean, o + 1, c) else { continue };
        for k in 1..list.len() {
            let (a, b) = list[k];
            if !keyword_at(clean, a, "do") {
                continue;
            }
            let bo = skip_ws(clean, a + 2);
            if clean.get(bo) != Some(&'{') {
                continue;
            }
            let Some(bc) = matching(clean, bo) else { continue };
            let w = skip_ws(clean, bc + 1);
            if !keyword_at(clean, w, "while") {
                continue;
            }
            let p = skip_ws(clean, w + 5);
            let Some(pc) = matching(clean, p) else { continue };
            let Some((v, init)) = start(clean, list[k - 1].0, list[k - 1].1) else { continue };
            let Some((op, bound)) = condition(clean, &text(clean, p + 1, pc), &v) else { continue };
            let (Some(i0), Some(e)) = (literal(&init), literal(&bound)) else { continue };
            let first_passes = match op {
                "<" => i0 < e,
                "<=" => i0 <= e,
                _ => i0 < e,
            };
            if !first_passes {
                continue;
            }
            let Some((sa, sb)) = find_step(clean, bo + 1, bc, &v) else { continue };
            // the counter: never named after its step, never written elsewhere in the body
            if !mentions(clean, sb, bc, &v).is_empty() {
                continue;
            }
            if mentions(clean, bo + 1, sa, &v).iter().any(|&m| written_at(clean, m, &v)) {
                continue;
            }
            let ind: String = line_indent(source, list[k - 1].0).iter().collect();
            let header = format!("for ({v} = {}; {v} {op} {}; {v}++)\n{ind}", init.trim(), bound.trim());
            // remove the step's whole line when it is alone on it
            let mut ls = sa;
            while ls > 0 && (source[ls - 1] == ' ' || source[ls - 1] == '\t') {
                ls -= 1;
            }
            let (ss, se) = if (ls == 0 || source[ls - 1] == '\n') && source.get(sb) == Some(&'\n') { (ls, sb + 1) } else { (sa, sb) };
            let base: Vec<Edit> = vec![
                (list[k - 1].0, bo, cs(&header)),
                (ss, se, vec![]),
                (bc + 1, b, vec![]),
            ];
            let mut fenced = base.clone();
            let mut inner = vec![];
            open_fences(clean, bo + 1, bc, &mut inner);
            inner.retain(|(x, y, _)| *y <= ss || *x >= se);
            fenced.extend(inner);
            for edits in [base, fenced] {
                let child = edit(source, &edits);
                if child != source && !out.iter().any(|(_, t): &(Vec<char>, Vec<char>)| *t == child) {
                    out.push((cs(FAMILY), child));
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "early_step_do_while_for.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const GATHER: &str = "inline static int lt(s32 a, s32 b)\n{\n  return a < b;\n}\n\nvoid f(s32 k)\n{\n  s32 i;\n  s32 t;\n  s32 n;\n  n = 0;\n  do\n  {\n    i = 0;\n  }\n  while (0);\n  do\n  {\n    {\n      t = (i * 3) * 8;\n      i += 1;\n      do\n      {\n        if ((A[t] != 0) && (B[t] == k))\n        {\n          ;\n          C[n] = t;\n          n += 1;\n        }\n      }\n      while (0);\n    }\n  }\n  while (lt(i, 8));\n  g(n);\n}\n";

    #[test]
    fn the_gather_loop_becomes_a_for_loop_with_its_fences_opened() {
        let out = texts(GATHER);
        assert_eq!(out.len(), 2);
        // the for loop alone
        assert!(out[0].contains("  for (i = 0; i < 8; i++)\n  {\n    {\n      t = (i * 3) * 8;\n      do\n"));
        assert!(!out[0].contains("lt(i, 8)"));
        // the combination: fences opened, the empty statement gone (the step that matched, 100 -> 0)
        assert_eq!(
            out[1],
            "inline static int lt(s32 a, s32 b)\n{\n  return a < b;\n}\n\nvoid f(s32 k)\n{\n  s32 i;\n  s32 t;\n  s32 n;\n  n = 0;\n  for (i = 0; i < 8; i++)\n  {\n    {\n      t = (i * 3) * 8;\n      {\n        if ((A[t] != 0) && (B[t] == k))\n        {\n          \n          C[n] = t;\n          n += 1;\n        }\n      }\n    }\n  }\n  g(n);\n}\n"
        );
    }

    #[test]
    fn a_plain_start_and_compare() {
        let out = texts("void f(void)\n{\n  s32 i;\n  i = 0;\n  do {\n    g(i);\n    i++;\n  } while (i < 4);\n}\n");
        assert_eq!(out[0], "void f(void)\n{\n  s32 i;\n  for (i = 0; i < 4; i++)\n  {\n    g(i);\n  }\n}\n");
    }

    #[test]
    fn other_shapes_stay() {
        // the counter is read after its step
        assert!(texts("void f(void)\n{\n  s32 i;\n  i = 0;\n  do {\n    i++;\n    g(i);\n  } while (i < 4);\n}\n").is_empty());
        // the start is not below the bound: the do body runs once where a for loop would not
        assert!(texts("void f(void)\n{\n  s32 i;\n  i = 4;\n  do {\n    g(i);\n    i++;\n  } while (i < 4);\n}\n").is_empty());
        // a bound that is not a literal
        assert!(texts("void f(s32 n)\n{\n  s32 i;\n  i = 0;\n  do {\n    g(i);\n    i++;\n  } while (i < n);\n}\n").is_empty());
        // written elsewhere in the body
        assert!(texts("void f(void)\n{\n  s32 i;\n  i = 0;\n  do {\n    if (h()) i = 2;\n    i++;\n  } while (i < 4);\n}\n").is_empty());
        // a helper that is not a plain less-than
        assert!(texts("int lt(s32 a, s32 b)\n{\n  return a <= b;\n}\nvoid f(void)\n{\n  s32 i;\n  i = 0;\n  do {\n    g(i);\n    i++;\n  } while (lt(i, 4));\n}\n").is_empty());
    }
}
