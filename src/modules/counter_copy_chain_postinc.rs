//! counter_copy_chain_postinc: a counter stepped through m2c's copies between calls (`temp = i + 1; t = temp; f(i);
//! i = t + 1; f(t); f(i); g(i + 1);`) written as the post-increments the source had (`f(i++); f(i++); f(i++); g(i);`).
//!
//! An N64 game built with KMC GCC 2.7.2 (`-G0 -mips3 -mgp32 -mfp32 -O2`) fills three slots of a table with
//! `f((i++ << 6) + base, ...)` and passes the final count to the next call. The target keeps `i` in one saved register
//! and steps it with `addiu $s2,$s2,1` right after each argument's shift. m2c spelled the steps as copies into fresh
//! temporaries (`temp = var_s2 + 1; temp_s2 = temp; ... var_s2 = temp_s2 + 1;`) and the last read as `var_s2 + 1`,
//! so the compiler stepped by two into a second register and kept `i + 1` for the last call (610 -> 0 with the
//! post-increments, the copies dropped and the last call's `do { } while (0)` fence opened). No family folded a
//! chain of copies: `increment_into_call_argument` folds one read-modify-write next to one call, and
//! `postinc_copy_merge` one `t = G; G = t + 1;` pair.
//!
//! Shape read, one statement per line: from a line `A = V + c;` or `A = V;` (`V` an integer local), every following
//! line is either such a copy of a name already in the chain (`X = Y + c;` / `X = Y;`) or a statement that reads
//! exactly one chain name (or `name + N` as a whole argument). The reads must see the counter's values 0, 1, 2, ...
//! in order; each read becomes `V++` when the next read sees the next value, else `V`. The copies are dropped. The
//! chain's temporaries must be read nowhere after it, and `V` only when its final value is the one the reads left.
//! Children: the rewrite as is, and with the run's `do { ... } while (0);` fences opened.

use super::integer_repair_support::view;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "counter_copy_chain_postinc",
    families: &["counter_copy_chain_postinc"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "counter_copy_chain_postinc";
const INTEGER_TYPES: &[&str] = &["s32", "u32", "s16", "u16", "s8", "u8", "int", "short", "char", "long"];

type Text = Vec<char>;

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(word_char)
}

fn parse_int(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// `X = Y + c;` or `X = Y;` (`Y + c` with `c` a literal): `(X, Y, c)`.
fn copy_line(line: &str) -> Option<(String, String, i64)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    let (left, right) = t.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if !is_ident(left) || right.starts_with('=') || left.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^']) {
        return None;
    }
    if is_ident(right) {
        return Some((left.into(), right.into(), 0));
    }
    let (y, c) = right.split_once('+')?;
    let (y, c) = (y.trim(), parse_int(c)?);
    is_ident(y).then(|| (left.into(), y.into(), c))
}

/// Word occurrences of `name` in `line`, skipping ones assigned to, stepped or reached through `.`/`->`.
fn occurrences(line: &[char], name: &str) -> Vec<usize> {
    let n: Text = name.chars().collect();
    let mut out = vec![];
    if line.len() < n.len() {
        return out;
    }
    for i in 0..=line.len() - n.len() {
        if line[i..i + n.len()] != *n || (i > 0 && word_char(line[i - 1])) {
            continue;
        }
        let end = i + n.len();
        if end < line.len() && word_char(line[end]) {
            continue;
        }
        let before: String = line[..i].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect();
        if before.starts_with('.') || before.starts_with(">-") || before.starts_with("++") || before.starts_with("--") {
            continue;
        }
        let after: String = line[end..].iter().filter(|c| !c.is_whitespace()).take(2).collect();
        if after.starts_with("++") || after.starts_with("--") || after.starts_with('.') || after.starts_with("->") {
            return vec![usize::MAX];
        }
        if after.starts_with('=') && !after.starts_with("==") {
            return vec![usize::MAX];
        }
        out.push(i);
    }
    out
}

/// A read `name` at `at`, extended over `+ N` when that ends an argument (`,` or `)` follows): `(end, extra)`.
fn read_extent(line: &[char], at: usize, name_len: usize) -> (usize, i64) {
    let end = at + name_len;
    let mut j = end;
    while j < line.len() && line[j].is_whitespace() {
        j += 1;
    }
    if j < line.len() && line[j] == '+' {
        let mut k = j + 1;
        while k < line.len() && line[k].is_whitespace() {
            k += 1;
        }
        let start = k;
        while k < line.len() && (line[k].is_ascii_alphanumeric()) {
            k += 1;
        }
        let num: String = line[start..k].iter().collect();
        let mut m = k;
        while m < line.len() && line[m].is_whitespace() {
            m += 1;
        }
        if let Some(c) = parse_int(&num) {
            if m < line.len() && (line[m] == ',' || line[m] == ')') {
                return (k, c);
            }
        }
    }
    (end, 0)
}

/// `do { X } while (0);` on one line: `X` with the line's indent.
fn open_fence(line: &str) -> Option<String> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let t = line.trim();
    let inner = t.strip_prefix("do")?.trim_start().strip_prefix('{')?;
    let inner = inner.trim_end().strip_suffix(';')?.trim_end().strip_suffix(')')?.trim_end().strip_suffix('0')?;
    let inner = inner.trim_end().strip_suffix('(')?.trim_end().strip_suffix("while")?.trim_end().strip_suffix('}')?;
    Some(format!("{indent}{}", inner.trim()))
}

fn integer_locals(lines: &[String]) -> Vec<String> {
    let mut out = vec![];
    for l in lines {
        let t = l.trim();
        let Some(rest) = t.strip_suffix(';') else { continue };
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.len() >= 2 && words[..words.len() - 1].iter().all(|w| INTEGER_TYPES.contains(w) || *w == "unsigned" || *w == "signed") {
            let n = words[words.len() - 1];
            if is_ident(n) {
                out.push(n.to_string());
            }
        }
    }
    out
}

struct Read {
    line: usize,
    start: usize,
    end: usize,
    offset: i64,
}

/// The rewrite of the chain starting at `first`, or `None`.
fn chain(lines: &[String], first: usize, locals: &[String]) -> Option<(usize, Vec<usize>, Vec<Read>, String, Vec<String>)> {
    let (a, v, c) = copy_line(&lines[first])?;
    if !locals.contains(&a) || !locals.contains(&v) || a == v {
        return None;
    }
    let mut map: Vec<(String, i64)> = vec![(v.clone(), 0), (a.clone(), c)];
    let mut dropped = vec![first];
    let mut reads: Vec<Read> = vec![];
    let mut i = first + 1;
    while i < lines.len() {
        let line = &lines[i];
        if let Some((x, y, k)) = copy_line(line) {
            if let Some(base) = map.iter().find(|(n, _)| *n == y).map(|(_, o)| *o) {
                if !locals.contains(&x) {
                    break;
                }
                map.retain(|(n, _)| *n != x);
                map.push((x, base + k));
                dropped.push(i);
                i += 1;
                continue;
            }
            break;
        }
        let chars: Text = line.chars().collect();
        let mut found: Vec<(usize, usize, i64)> = vec![];
        let mut bad = false;
        for (n, o) in &map {
            for at in occurrences(&chars, n) {
                if at == usize::MAX {
                    bad = true;
                    continue;
                }
                let (end, extra) = read_extent(&chars, at, n.chars().count());
                found.push((at, end, o + extra));
            }
        }
        if bad || found.len() != 1 || !line.contains('(') || line.trim_start().starts_with("if") || line.contains('{') && open_fence(line).is_none() {
            break;
        }
        let (start, end, offset) = found[0];
        reads.push(Read { line: i, start, end, offset });
        i += 1;
    }
    if reads.len() < 2 || dropped.len() < 2 {
        return None;
    }
    // Trim trailing reads that break the 0, 1, 2, ... order.
    let mut emitted = 0i64;
    let mut kept = 0;
    for r in &reads {
        if r.offset != emitted && r.offset != emitted + 1 {
            break;
        }
        if r.offset == emitted + 1 {
            if kept == 0 {
                break;
            }
            emitted += 1;
        }
        kept += 1;
    }
    if kept < 2 || reads[0].offset != 0 {
        return None;
    }
    reads.truncate(kept);
    let last = reads[kept - 1].line;
    let dropped: Vec<usize> = dropped.into_iter().filter(|d| *d < last).collect();
    // Every copy dropped must come before the last read, and the chain names must be dead afterwards.
    let names: Vec<String> = map.iter().map(|(n, _)| n.clone()).collect();
    let after: Vec<String> = lines[last + 1..].to_vec();
    let final_v = {
        let mut m: Vec<(String, i64)> = vec![(v.clone(), 0)];
        for d in &dropped {
            let (x, y, k) = copy_line(&lines[*d]).unwrap();
            let base = m.iter().find(|(n, _)| *n == y).map(|(_, o)| *o).unwrap_or(0);
            m.retain(|(n, _)| *n != x);
            m.push((x, base + k));
        }
        m.iter().find(|(n, _)| *n == v).map(|(_, o)| *o).unwrap_or(0)
    };
    for n in &names {
        let used = after.iter().any(|l| !occurrences(&l.chars().collect::<Text>(), n).is_empty());
        if used && (*n != v || final_v != count_steps(&reads)) {
            return None;
        }
    }
    Some((last, dropped, reads, v, names))
}

/// The counter's value after the rewritten reads: one per `V++`.
fn count_steps(reads: &[Read]) -> i64 {
    let mut n = 0;
    for w in reads.windows(2) {
        if w[1].offset == w[0].offset + 1 {
            n += 1;
        }
    }
    n
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<String> = body.split('\n').map(String::from).collect();
    let locals = integer_locals(&lines);
    let mut out: Vec<(String, Text)> = vec![];
    for first in 0..lines.len() {
        let Some((_, dropped, reads, v, _)) = chain(&lines, first, &locals) else { continue };
        for fences in [false, true] {
            let mut new = lines.clone();
            for (j, r) in reads.iter().enumerate() {
                let next_steps = reads.get(j + 1).is_some_and(|n| n.offset == r.offset + 1);
                let chars: Text = lines[r.line].chars().collect();
                let mut text: String = chars[..r.start].iter().collect();
                text.push_str(&v);
                if next_steps {
                    text.push_str("++");
                }
                text.extend(chars[r.end..].iter());
                if fences {
                    if let Some(open) = open_fence(&text) {
                        text = open;
                    }
                }
                new[r.line] = text;
            }
            let kept: Vec<String> = new.into_iter().enumerate().filter(|(k, _)| !dropped.contains(k)).map(|(_, l)| l).collect();
            let mut text: Text = source[..part.opening + 1].to_vec();
            text.extend(kept.join("\n").chars());
            text.extend_from_slice(&source[part.end - 1..]);
            if text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((FAMILY.to_string(), text));
            }
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "counter_copy_chain_postinc.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]));
    Some(list(&found, |(family, source)| tuple(&[s(&family.chars().collect::<Text>()), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "void f(void *arg0) {
    s32 var_s4;
    s32 temp_s2;
    s32 var_s2;
    s32 temp;

    var_s2 = 0;
    var_s4 = 0x4E;
    if (D_82760 == 0) {
        var_s2 = 1;
    }
    temp = var_s2 + 1;
    temp_s2 = temp;
    g((var_s2 << 6) + D_81CE8, D_68E8, 5, NULL);
    var_s2 = temp_s2 + 1;
    g((temp_s2 << 6) + D_81CE8, D_68F0, -1, NULL);
    g((var_s2 << 6) + D_81CE8, D_6904, -1, NULL);
    do { h(arg0, 0xA, var_s4, 0x14A, var_s2 + 1); } while (0);
    k(D_B428 - 0x84);
}
";

    fn run(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Text>(), &"f".chars().collect::<Text>())
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn folds_the_copy_chain_into_post_increments() {
        let out = run(BEST);
        let want = "    g((var_s2++ << 6) + D_81CE8, D_68E8, 5, NULL);
    g((var_s2++ << 6) + D_81CE8, D_68F0, -1, NULL);
    g((var_s2++ << 6) + D_81CE8, D_6904, -1, NULL);
    h(arg0, 0xA, var_s4, 0x14A, var_s2);
    k(D_B428 - 0x84);";
        assert!(out.iter().any(|t| t.contains(want) && !t.contains("temp_s2 = ") && !t.contains("temp = ")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("do { h(arg0, 0xA, var_s4, 0x14A, var_s2); } while (0);")));
    }

    #[test]
    fn leaves_a_chain_whose_temporary_is_read_later() {
        let src = BEST.replace("    k(D_B428 - 0x84);", "    k(temp_s2);");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn leaves_reads_out_of_order() {
        let src = "void f(void) {
    s32 i;
    s32 t;
    t = i + 1;
    g(t);
    g(i);
}
";
        assert!(run(src).is_empty());
    }
}
