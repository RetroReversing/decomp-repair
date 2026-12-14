//! Two copies between volatile locals, both reads staged before both writes.
//!
//! Matched on an N64 method built by KMC gcc 2.7.2 (`-G0 -mips3 -mgp32 -mfp32 -O2`), 38 instructions, 70 -> 0 with
//! this one edit. The saved best kept its stack slots alive as `volatile` locals and ended with two copies
//! (`sp20 = sp28; sp10 = sp18;`). The target loads both sources (`lw $v0,0x28($sp)`, `lw $v1,0x18($sp)`) before
//! either store; a volatile access is never reordered, so the two statements as written give load, store, load,
//! store in one register. Written as
//!
//! ```c
//! { s32 a = sp28; s32 b = sp18; sp20 = a; sp10 = b; }
//! ```
//!
//! it was exact. `copy_load_hoist` leaves functions with a `volatile` alone and only reads typed memory cells, so it
//! never offered this. The rewrite is faithful only when neither copy's destination is the other's source, which
//! distinct named locals guarantee once the names differ.
//!
//! `volatile_copy_pair_stage`:
//! For each pair of adjacent statements `A = B; C = D;` on their own lines, where all four are names declared
//! `volatile T name;` with one scalar type T, A != D and C != B: the pair replaced by a block that reads B and
//! D into two fresh locals of type T and then stores them. At most `LIMIT` children.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_copy_pair_stage",
    families: &["volatile_copy_pair_stage"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_copy_pair_stage";
const LIMIT: usize = 8;

fn ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// `volatile T name;` declarations: name -> T.
fn volatiles(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("volatile ") else { continue };
        let Some(body) = rest.strip_suffix(';') else { continue };
        let words: Vec<&str> = body.split_whitespace().collect();
        if words.len() < 2 || !words.iter().all(|w| ident(w)) {
            continue;
        }
        let name = words[words.len() - 1].to_string();
        out.push((name, words[..words.len() - 1].join(" ")));
    }
    out
}

/// `A = B;` with both plain names.
fn copy(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_suffix(';')?;
    let (l, r) = body.split_once('=')?;
    let (l, r) = (l.trim(), r.trim());
    if l.is_empty() || l.ends_with(['!', '<', '>', '=', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    (ident(l) && ident(r)).then(|| (l.to_string(), r.to_string()))
}

fn fresh(src: &str, base: &str) -> String {
    let mut n = 0;
    loop {
        let name = if n == 0 { base.to_string() } else { format!("{base}{n}") };
        let taken = src
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|w| w == name);
        if !taken {
            return name;
        }
        n += 1;
    }
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("volatile") {
        return vec![];
    }
    let vols = volatiles(&src);
    let ty = |n: &str| vols.iter().find(|(v, _)| v == n).map(|(_, t)| t.clone());
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut out = Vec::new();
    for i in 0..lines.len().saturating_sub(1) {
        let (Some((a, b)), Some((c, d))) = (copy(lines[i]), copy(lines[i + 1])) else { continue };
        if a == d || c == b || a == c {
            continue;
        }
        let Some(t) = ty(&a) else { continue };
        if [&b, &c, &d].iter().any(|n| ty(n).as_deref() != Some(t.as_str())) {
            continue;
        }
        let x = fresh(&src, "copy_a");
        let y = fresh(&format!("{src} {x}"), "copy_b");
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let nl = if lines[i + 1].ends_with('\n') { "\n" } else { "" };
        let block = format!("{indent}{{ {t} {x} = {b}; {t} {y} = {d};\n{indent}{a} = {x};\n{indent}{c} = {y}; }}{nl}");
        let mut next = String::new();
        for (j, l) in lines.iter().enumerate() {
            if j == i {
                next.push_str(&block);
            } else if j != i + 1 {
                next.push_str(l);
            }
        }
        out.push((cs(FAMILY), cs(&next)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_copy_pair_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    volatile s32 sp10;\n    volatile s32 sp18;\n    volatile s32 sp20;\n    volatile s32 sp28;\n    g();\n    sp20 = sp28;\n    sp10 = sp18;\n}\n";

    #[test]
    fn stages_both_reads_before_both_writes() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("{ s32 copy_a = sp28; s32 copy_b = sp18;\n    sp20 = copy_a;\n    sp10 = copy_b; }\n}"), "{t}");
    }

    #[test]
    fn leaves_dependent_or_plain_copies() {
        let dep = SRC.replace("sp10 = sp18;", "sp10 = sp20;");
        assert!(variants(&cs(&dep), &cs("f")).is_empty());
        let plain = SRC.replace("volatile ", "");
        assert!(variants(&cs(&plain), &cs("f")).is_empty());
    }
}
