//! scratch_slot_rename: a local scratch array whose elements only hold copies of one value (m2c's `void *t[11]` for
//! the stack temporaries an inlined C++ helper leaves), with two of its slots exchanged and a copy read from another
//! slot that holds the same value.
//!
//! SN GCC 2.8.1 (`-G0 -mips3 -O2`), on a 52-instruction list-node handler: the saved best wrote `t[2] = p; t[4] = t[2];
//! ...; t[8] = t[4];` and the target's frame stores went to the slots of `t[8]` and, after the call, a reload of `t[6]`
//! into `t[4]` (three `s` rows, 113 -> 110). The array is never addressed except at one other slot, so which slot holds
//! which copy is a free choice of the source and only the frame offsets show it; a slot read after a call is reloaded
//! from the frame, so the slot a copy reads from is a byte too. The child exchanges two slots everywhere and, in that
//! child, reads one copy from another slot known to hold the same value (each a child of its own, the exchange alone
//! as well). Slots whose address is taken (`&t[10]`) are never moved. Value classes are tracked over straight-line
//! statements and forgotten at every brace.

use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "scratch_slot_rename";
const LIMIT: usize = 96;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The byte range of the function's body (inside its braces).
fn body(src: &str, name: &str) -> Option<(usize, usize)> {
    let b = src.as_bytes();
    let mut from = 0;
    while let Some(off) = src[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && word(b[at - 1] as char) {
            continue;
        }
        let mut k = at + name.len();
        while k < b.len() && (b[k] as char).is_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'(' {
            continue;
        }
        let mut depth = 0i32;
        while k < b.len() {
            match b[k] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        k += 1;
        while k < b.len() && (b[k] as char).is_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'{' {
            continue;
        }
        let open = k;
        let mut depth = 0i32;
        while k < b.len() {
            match b[k] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open + 1, k));
                    }
                }
                _ => {}
            }
            k += 1;
        }
        return None;
    }
    None
}

/// `TYPE NAME[N];` declared alone on a line: the array's name.
fn array_decl(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.strip_suffix(';')?.trim_end();
    let t = t.strip_suffix(']')?;
    let (head, n) = t.rsplit_once('[')?;
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let head = head.trim_end();
    let nm: String = head.chars().rev().take_while(|c| word(*c)).collect::<Vec<_>>().into_iter().rev().collect();
    let ty = head[..head.len() - nm.len()].trim();
    if nm.is_empty() || nm.chars().next().unwrap().is_ascii_digit() || ty.is_empty() || ty.contains(['=', '(', ',']) {
        return None;
    }
    Some(nm)
}

/// Every use of `arr` in `text` as (start, end of `arr[k]`, k, address taken); None when one is not `arr[digits]`.
fn uses(text: &str, arr: &str) -> Option<Vec<(usize, usize, u32, bool)>> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(off) = text[from..].find(arr) {
        let at = from + off;
        from = at + arr.len();
        if (at > 0 && word(b[at - 1] as char)) || (from < b.len() && word(b[from] as char)) {
            continue;
        }
        if from >= b.len() || b[from] != b'[' {
            return None;
        }
        let close = text[from..].find(']')? + from;
        let k: u32 = text[from + 1..close].trim().parse().ok()?;
        let mut p = at;
        while p > 0 && (b[p - 1] as char).is_whitespace() {
            p -= 1;
        }
        let addr = p > 0 && b[p - 1] == b'&' && !(p > 1 && b[p - 2] == b'&');
        out.push((at, close + 1, k, addr));
    }
    Some(out)
}

/// A statement that calls a function (`name(`, not a cast, `if`, `sizeof` or the like).
fn calls(t: &str) -> bool {
    let b = t.as_bytes();
    (1..b.len()).any(|k| {
        if b[k] != b'(' || !word(b[k - 1] as char) {
            return false;
        }
        let mut s = k;
        while s > 0 && word(b[s - 1] as char) {
            s -= 1;
        }
        !matches!(&t[s..k], "if" | "while" | "for" | "switch" | "return" | "sizeof")
    })
}

/// `text` with slots `i` and `j` of `arr` exchanged.
fn swap(text: &str, arr: &str, i: u32, j: u32) -> Option<String> {
    let us = uses(text, arr)?;
    let mut out = String::new();
    let mut last = 0;
    for (s, e, k, _) in us {
        out.push_str(&text[last..s]);
        let n = if k == i { j } else if k == j { i } else { k };
        out.push_str(&format!("{}[{}]", arr, n));
        last = e;
    }
    out.push_str(&text[last..]);
    Some(out)
}

/// Each copy `arr[a] = arr[b];` that can read another slot holding the same value: (line start, line end, new line).
fn resources(text: &str, arr: &str) -> Vec<(usize, usize, String)> {
    let mut class: std::collections::HashMap<u32, usize> = Default::default();
    let mut fresh = 0usize;
    let mut out = vec![];
    let mut pos = 0;
    let mut after_call = false;
    for line in text.split_inclusive('\n') {
        let (start, end) = (pos, pos + line.len());
        pos = end;
        if line.contains('{') || line.contains('}') {
            class.clear();
            after_call = false;
            continue;
        }
        let t = line.trim();
        if calls(t) {
            after_call = true;
            continue;
        }
        let Some(us) = uses(t, arr) else { continue };
        let Some(stmt) = t.strip_suffix(';') else {
            if !us.is_empty() {
                class.clear();
            }
            continue;
        };
        let lhs = match stmt.split_once(" = ") {
            Some((l, r)) if !l.trim().ends_with(['+', '-', '*', '/', '|', '&', '^', '<', '>', '!']) => Some((l.trim(), r.trim())),
            _ => None,
        };
        let Some((l, r)) = lhs else { continue };
        let Some(&(_, le, a, _)) = us.first().filter(|u| u.0 == 0 && u.1 == l.len()) else {
            if l.contains(arr) {
                class.clear();
            }
            continue;
        };
        let _ = le;
        let src_slot = us.get(1).filter(|u| t[u.0..u.1] == *r).map(|u| u.2);
        match src_slot {
            Some(b) => {
                let cb = *class.entry(b).or_insert_with(|| {
                    fresh += 1;
                    fresh
                });
                let mut alts: Vec<u32> = class.iter().filter(|(k, v)| **v == cb && **k != a && **k != b).map(|(k, _)| *k).collect();
                alts.sort();
                // Before a call every slot of the class is still in a register, so the slot read changes nothing.
                for c in alts.into_iter().filter(|_| after_call) {
                    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
                    let tail = if line.ends_with('\n') { "\n" } else { "" };
                    out.push((start, end, format!("{}{} = {}[{}];{}", indent, l, arr, c, tail)));
                }
                class.insert(a, cb);
            }
            None => {
                fresh += 1;
                class.insert(a, fresh);
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let Some((b0, b1)) = body(&src, &name) else { return out };
    let text = &src[b0..b1];
    let mut pos = 0;
    let mut arrays = vec![];
    for line in text.split_inclusive('\n') {
        if let Some(a) = array_decl(line) {
            arrays.push((a, pos + line.len()));
        }
        pos += line.len();
    }
    let mut seen = std::collections::HashSet::new();
    seen.insert(src.clone());
    for (arr, after) in arrays {
        let rest = &text[after..];
        let Some(us) = uses(rest, &arr) else { continue };
        let taken: std::collections::HashSet<u32> = us.iter().filter(|u| u.3).map(|u| u.2).collect();
        let mut slots: Vec<u32> = us.iter().map(|u| u.2).filter(|k| !taken.contains(k)).collect();
        slots.sort();
        slots.dedup();
        if slots.len() < 2 || us.iter().filter(|u| !u.3).count() < 3 {
            continue;
        }
        let mut push = |label: String, new_rest: &str, out: &mut Vec<(Text, Text)>| {
            let whole = format!("{}{}{}", &src[..b0 + after], new_rest, &src[b0 + after + rest.len()..]);
            if out.len() < LIMIT && seen.insert(whole.clone()) {
                out.push((cs(&label), cs(&whole)));
            }
        };
        let mut bases = vec![(String::from("keep"), rest.to_string())];
        for (x, &i) in slots.iter().enumerate() {
            for &j in &slots[x + 1..] {
                if let Some(s) = swap(rest, &arr, i, j) {
                    bases.push((format!("swap {}[{}],{}[{}]", arr, i, arr, j), s));
                }
            }
        }
        for (label, base) in &bases {
            if label != "keep" {
                push(format!("{FAMILY}: {label}"), base, &mut out);
            }
            for (s, e, line) in resources(base, &arr) {
                let new_rest = format!("{}{}{}", &base[..s], line, &base[e..]);
                push(format!("{FAMILY}: {label}; {}", line.trim()), &new_rest, &mut out);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scratch_slot_rename.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *a) {\n    void *t[11];\n    if (a != 0) {\n        t[2] = ((void **)a)[5];\n        t[4] = t[2];\n        t[10] = (char *)a + 8;\n        t[6] = t[2];\n        g(t[2], &t[10]);\n        t[8] = t[4];\n        t[0] = t[2];\n    }\n}\n";

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn exchanges_slots_and_reads_an_equal_slot() {
        let want = "        t[2] = ((void **)a)[5];\n        t[8] = t[2];\n        t[10] = (char *)a + 8;\n        t[6] = t[2];\n        g(t[2], &t[10]);\n        t[4] = t[6];\n        t[0] = t[2];\n";
        let all = all(SRC);
        assert!(all.len() < LIMIT, "{}", all.len());
        assert!(all.iter().any(|v| v.contains(want)), "{:#?}", all);
    }

    #[test]
    fn never_moves_an_address_taken_slot() {
        let all = all(SRC);
        assert!(!all.is_empty());
        for v in all {
            assert!(v.contains("t[10] = (char *)a + 8;") && v.contains(", &t[10]);"), "{v}");
        }
    }

    #[test]
    fn refuses_an_array_read_by_a_variable_index() {
        let src = "void f(int i) {\n    int t[4];\n    t[0] = 1;\n    t[1] = t[0];\n    t[2] = t[1];\n    g(t[i]);\n}\n";
        assert!(all(src).is_empty());
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("scratch_slot_rename.variants", &["void f(void){}", "f"]).is_some());
    }
}
