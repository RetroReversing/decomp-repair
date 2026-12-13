//! argument_sum_dead_local: the tail of a call argument's sum (`base + a + b`) computed first into a local the function
//! has no live value in at that call (one it sets again before reading it later), and the argument written `base + local`.
//!
//! A call `f(cam.x + ((*rnd++ - 0x80) << 9) + SIN(cam.angle) * 4, cam.y - K, cam.z + ((*rnd++ - 0x80) << 9) +
//! COS(cam.angle) * 4, ...)` kept the target's instructions, but its registers and the order of the last adds were the
//! wrong ones: the target adds `base + (offset)` with the offset's two parts summed in a temporary register first, and
//! loads `cam.x` straight into `$a0`. Grouping the parentheses (`base + (a + b)`), a fresh local of its own, a
//! `do { } while (0)` fence around the call and an inline helper all moved the offset sum but never all of it.
//! Writing the two offsets into `dx` and `dz`, locals the function only uses much later (for a distance test, set again
//! there before they are read), matched it: the two offsets became pseudos with two sets each, so global allocation
//! (global.c) gave them registers, and the later distance test got the target's `$t1`/`$t0` instead of `$a3`/`$a0`,
//! which in turn freed `$a0` for a delay-slot fill the target has (SN64 GCC 2.7.2 `-G0 -mips3 -O2`, a 1001-instruction
//! N64 game-state update with two such calls: 660 -> 0, the app's judge byte-identical). A hypothesis read from the
//! dumps, not from the compiler source: the reuse matters because a pseudo set more than once is never local-alloc's,
//! and its conflicts now span both lifetimes. Observed on one function.
//!
//! Offered per call (every argument of the call that has the shape, each in its own host) and once for every such call
//! together (the same hosts, since the calls are separate statements), for each run of consecutive integer locals in
//! declaration order that are dead across the call (`dead_scratch_reuse::valid`). Only statements in a braced block, at
//! the function's paren depth 0, whose other arguments and sum bases have no side effects.
use super::dead_scratch_reuse::valid;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, slice, slice_from, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "argument_sum_dead_local",
    families: &["argument_sum_dead_local"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "argument_sum_dead_local";
const LIMIT: usize = 12;
/// Host windows tried per call (consecutive dead locals in declaration order).
const WINDOWS: usize = 3;
/// The 32-bit integer types a host may have (the staged sum is an `int`).
const TYPES: &str = r"(?:signed\s+int|unsigned\s+int|signed|unsigned|int|long|s32|u32)";
const KEYWORDS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The function's outermost-block integer locals, in declaration order: (name, type).
fn locals(clean: &[char], lo: usize, hi: usize) -> Vec<(Text, String)> {
    let decl = re(&format!(r"(?:\A|(?<=[;{{}}]))\s*({TYPES})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    let item = re(IDENT);
    let mut out = vec![];
    for m in decl.find_all(slice(clean, lo, hi)) {
        let at = lo + m[4].unwrap();
        if depth(clean, lo, at).1 != 0 {
            continue;
        }
        let kind: String = st(group(slice(clean, lo, hi), &m, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
        let list = group(slice(clean, lo, hi), &m, 2).to_vec();
        for it in item.find_all(&list) {
            out.push((group(&list, &it, 0).to_vec(), kind.clone()));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.retain(|(n, _)| {
        let first = !seen.contains(n);
        seen.push(n.clone());
        first
    });
    out
}

/// (paren depth, brace depth) at `at`, counted from `lo`.
fn depth(clean: &[char], lo: usize, at: usize) -> (i64, i64) {
    let (mut p, mut b) = (0i64, 0i64);
    for &c in slice(clean, lo, at) {
        match c {
            '(' => p += 1,
            ')' => p -= 1,
            '{' => b += 1,
            '}' => b -= 1,
            _ => {}
        }
    }
    (p, b)
}

/// The index of the `)` closing the `(` at `open`.
fn closing(clean: &[char], open: usize) -> Option<usize> {
    let mut d = 0i64;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => d += 1,
            ')' | ']' | '}' => {
                d -= 1;
                if d == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Top-level comma-separated spans of `clean[a..b]` (absolute).
fn arguments(clean: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let (mut d, mut start, mut out) = (0i64, a, vec![]);
    for i in a..b {
        match clean[i] {
            '(' | '[' | '{' => d += 1,
            ')' | ']' | '}' => d -= 1,
            ',' if d == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push((start, b));
    out
}

/// No assignment, increment, decrement or call in `t` (a function-like macro reads as a call: declined).
fn pure(t: &[char]) -> bool {
    let s = st(t);
    !(s.contains("++") || s.contains("--") || re(r"(?<![=!<>])=(?!=)").search(t, 0).is_some() || re(r"\w\s*\(").search(t, 0).is_some())
}

/// For an argument `base + rest` (top-level `+`/`-` only, at least three terms, the first operator `+`, `base` pure):
/// the span of `rest` (absolute, trimmed) and of `base`.
fn sum_tail(clean: &[char], a: usize, b: usize) -> Option<((usize, usize), (usize, usize))> {
    let mut d = 0i64;
    let mut ops: Vec<(usize, char)> = vec![];
    let mut last_operand = false;
    let mut i = a;
    while i < b {
        let c = clean[i];
        match c {
            '(' | '[' => {
                d += 1;
                last_operand = false;
            }
            ')' | ']' => {
                d -= 1;
                last_operand = true;
            }
            _ if d > 0 => {}
            '+' | '-' => {
                let next = clean.get(i + 1).copied().unwrap_or(' ');
                if next == c || (c == '-' && next == '>') || next == '=' {
                    // `++`, `--`, `->`, `+=`: not a binary operator here
                    if next == '>' {
                        last_operand = false;
                    } else {
                        last_operand = true;
                    }
                    i += 2;
                    continue;
                }
                if last_operand {
                    ops.push((i, c));
                }
                last_operand = false;
            }
            '?' | ':' | '<' | '>' | '=' | '&' | '|' | '^' | '!' | ',' => return None,
            c if c.is_whitespace() => {}
            _ => last_operand = true,
        }
        i += 1;
    }
    if ops.len() < 2 || ops[0].1 != '+' {
        return None;
    }
    let trim = |s: usize, e: usize| -> (usize, usize) {
        let (mut s, mut e) = (s, e);
        while s < e && clean[s].is_whitespace() {
            s += 1;
        }
        while e > s && clean[e - 1].is_whitespace() {
            e -= 1;
        }
        (s, e)
    };
    let base = trim(a, ops[0].0);
    let rest = trim(ops[0].0 + 1, b);
    if base.0 == base.1 || rest.0 == rest.1 || !pure(slice(clean, base.0, base.1)) {
        return None;
    }
    Some((rest, base))
}

/// One call statement that has arguments of the shape: its span (start of the statement, end after `;`), the
/// indentation, and per argument of the shape (base span, rest span).
struct Site {
    start: usize,
    end: usize,
    indent: Text,
    tails: Vec<((usize, usize), (usize, usize))>,
}

fn sites(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<Site> {
    let head = re(&format!(r"\A(?:{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[[^\[\]]*\])*\s*=(?!=)\s*)?({IDENT})\s*\("));
    let mut out = vec![];
    let mut i = lo;
    while i < hi {
        let c = clean[i];
        let starts = (c.is_ascii_alphabetic() || c == '_') && (i == 0 || !(clean[i - 1].is_alphanumeric() || clean[i - 1] == '_'));
        if !starts {
            i += 1;
            continue;
        }
        let prev = slice(clean, lo, i).iter().rev().find(|c| !c.is_whitespace()).copied().unwrap_or('{');
        if !matches!(prev, ';' | '{' | '}') || depth(clean, lo, i).0 != 0 {
            i += 1;
            continue;
        }
        let Some(m) = head.search(slice(clean, i, hi), 0) else {
            i += 1;
            continue;
        };
        let callee = st(group(slice(clean, i, hi), &m, 1));
        if KEYWORDS.contains(&callee.as_str()) {
            i += 1;
            continue;
        }
        let open = i + m[1].unwrap() - 1;
        let Some(close) = closing(clean, open) else { break };
        let after = slice_from(clean, close + 1).iter().position(|c| !c.is_whitespace()).map(|p| close + 1 + p);
        let Some(semi) = after.filter(|&p| p < hi && clean[p] == ';') else {
            i += 1;
            continue;
        };
        // the left-hand side must be pure too (it is evaluated after the staged sums either way, but keep it simple)
        let lhs = st(slice(clean, i, i + m[2].unwrap()));
        if lhs.contains("++") || lhs.contains("--") || lhs.contains('(') {
            i = semi + 1;
            continue;
        }
        let args = arguments(clean, open + 1, close);
        let tails: Vec<_> = args.iter().filter_map(|&(a, b)| sum_tail(clean, a, b)).collect();
        if !tails.is_empty() {
            // every part not staged must be free of side effects: the staged sums are evaluated before it now
            let staged: Vec<(usize, usize)> = tails.iter().map(|t| t.0).collect();
            let others_pure = args.iter().all(|&(a, b)| {
                if let Some(t) = tails.iter().find(|t| t.1 .0 >= a && t.0 .1 <= b) {
                    pure(slice(clean, t.1 .0, t.1 .1))
                } else {
                    pure(slice(clean, a, b))
                }
            });
            let line = source[..i].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
            let indent: Text = source[line..i].to_vec();
            if others_pure && staged.len() == tails.len() && indent.iter().all(|c| c.is_whitespace()) {
                out.push(Site { start: i, end: semi + 1, indent, tails });
            }
        }
        i = semi + 1;
    }
    out
}

fn hosts_for(clean: &[char], lo: usize, hi: usize, all: &[(Text, String)], site: &Site) -> Vec<Text> {
    // `&name` as an address, not the `&&` or bitwise `&` before it (`dx * dx < k && diff < 4` takes no address)
    let taken = |n: &[char]| {
        re(&format!(r"(?&)\s*{}\b", st(&escape(n)))).find_all(slice(clean, lo, hi)).iter().any(|m| {
            let at = lo + m[0].unwrap();
            let prev = slice(clean, lo, at).iter().rev().find(|c| !c.is_whitespace()).copied().unwrap_or(';');
            !(prev == '&' || prev.is_alphanumeric() || prev == '_' || prev == ')' || prev == ']')
        })
    };
    let used_in = |n: &[char]| re(&format!(r"(?<![\w.>]){}\b", st(&escape(n)))).search(slice(clean, site.start, site.end), 0).is_some();
    all.iter()
        .filter(|(n, _)| !taken(n) && !used_in(n) && valid(clean, lo, hi, n, site.start, site.end) == Some(true))
        .map(|(n, _)| n.clone())
        .collect()
}

fn rewrite(source: &[char], site: &Site, hosts: &[Text]) -> Vec<Edit> {
    let mut staged: Text = vec![];
    let mut edits: Vec<Edit> = vec![];
    for (((rs, re_), _), host) in site.tails.iter().zip(hosts) {
        staged.extend(host.iter());
        staged.extend(cs(" = "));
        staged.extend_from_slice(&source[*rs..*re_]);
        staged.extend(cs(";\n"));
        staged.extend_from_slice(&site.indent);
        edits.push((*rs, *re_, host.clone()));
    }
    edits.push((site.start, site.start, staged));
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let all = locals(clean, lo, hi);
    if all.is_empty() {
        return vec![];
    }
    let found = sites(source, clean, lo, hi);
    // per site: the windows of consecutive dead hosts (in declaration order) wide enough for its sums
    let mut windows: Vec<Vec<Vec<Text>>> = vec![];
    for site in &found {
        let dead = hosts_for(clean, lo, hi, &all, site);
        let k = site.tails.len();
        let mut list = vec![];
        if dead.len() >= k {
            for w in 0..=(dead.len() - k) {
                list.push(dead[w..w + k].to_vec());
                if list.len() >= WINDOWS {
                    break;
                }
            }
        }
        windows.push(list);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut push = |text: Text, out: &mut Vec<(String, Text)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT {
            out.push((FAMILY.to_string(), text));
        }
    };
    // every site together, with the same window where each site has it (the calls are separate statements)
    if found.len() > 1 {
        for w in 0..WINDOWS {
            let mut edits: Vec<Edit> = vec![];
            for (site, list) in found.iter().zip(&windows) {
                if let Some(hosts) = list.get(w) {
                    edits.extend(rewrite(source, site, hosts));
                }
            }
            if !edits.is_empty() {
                push(edit(source, &edits), &mut out);
            }
        }
    }
    for (site, list) in found.iter().zip(&windows) {
        for hosts in list {
            push(edit(source, &rewrite(source, site, hosts)), &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_sum_dead_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    s32 diff;\n    s32 dx;\n    s32 dz;\n\n    if (D_1 != 0) {\n        spawned = spawn(cam.x + ((*rnd++ - 0x80) << 9) + SIN(cam.angle) * 4,\n                        cam.y - 0x18000,\n                        cam.z + ((*rnd++ - 0x80) << 9) + COS(cam.angle) * 4,\n                        0, 0x1800);\n        spawned->a = 1;\n    }\n    if (D_2 != 0) {\n        spawn(cam.x + ((*rnd++ - 0x80) << 9) + SIN(cam.angle) * 4, cam.y, cam.z + ((*rnd++ - 0x80) << 9) + COS(cam.angle) * 4, 0, 0x2000);\n    }\n    dx = (t.x - o.x) >> 8;\n    dz = (t.z - o.z) >> 8;\n    diff = t.a & 0xFFF;\n    if (dx * dx + dz * dz < 5 && diff < 4) {\n        g();\n    }\n}\n";

    #[test]
    fn both_calls_stage_their_offsets_in_the_later_distance_locals() {
        let k = kids(SRC);
        let c = k.iter().find(|c| c.contains("        dx = ((*rnd++ - 0x80) << 9) + SIN(cam.angle) * 4;\n        dz = ((*rnd++ - 0x80) << 9) + COS(cam.angle) * 4;\n        spawned = spawn(cam.x + dx,\n                        cam.y - 0x18000,\n                        cam.z + dz,\n"))
            .unwrap_or_else(|| panic!("no child stages dx/dz in the first call: {k:#?}"));
        assert!(c.contains("        spawn(cam.x + dx, cam.y, cam.z + dz, 0, 0x2000);\n"), "{c}");
        assert!(c.contains("    dx = (t.x - o.x) >> 8;\n"), "{c}");
        // one child per site too
        assert!(k.iter().any(|c| c.contains("spawned = spawn(cam.x + dx,") && c.contains("spawn(cam.x + ((*rnd++")), "{k:#?}");
    }

    #[test]
    fn a_local_read_after_the_call_without_a_write_is_no_host() {
        let src = SRC.replace("    dx = (t.x - o.x) >> 8;\n", "    h(dx);\n    dx = (t.x - o.x) >> 8;\n");
        let k = kids(&src);
        assert!(!k.iter().any(|c| c.contains("    dx = ((*rnd++")), "{k:#?}");
        // diff and dz are still dead there
        assert!(k.iter().any(|c| c.contains("    diff = ((*rnd++") || c.contains("    dz = ((*rnd++")), "{k:#?}");
    }

    #[test]
    fn a_base_with_side_effects_or_an_unbraced_call_is_left_alone() {
        let src = "void f(void) {\n    s32 a;\n    s32 b;\n\n    if (x) g(p++ + q + r);\n    g(*p++ + q + r);\n    a = 1;\n    b = 2;\n    h(a, b);\n}\n";
        assert!(kids(src).is_empty(), "{:#?}", kids(src));
        let two_terms = "void f(void) {\n    s32 a;\n\n    g(x + y);\n    a = 1;\n    h(a);\n}\n";
        assert!(kids(two_terms).is_empty());
        // a host whose address is taken is never offered; `&&` before a host is no address
        let address = SRC.replace("        g();\n", "        g(&dz);\n");
        assert!(!kids(&address).iter().any(|c| c.contains("    dz = ((*rnd++")), "{:#?}", kids(&address));
    }
}
