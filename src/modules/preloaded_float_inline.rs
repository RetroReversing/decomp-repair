//! Rust-only repair: float fields m2c loaded into locals ahead of the arithmetic, read where they are used, with the
//! stores through pointers collected at the end:
//!
//! ```c
//! a = q->y; b = *(f32 *)((char *)r + 8);      f32 __out0, __out4;
//! *(f32 *)((char *)p + 0) = a * b;       ->   __out0 = q->y * *(f32 *)((char *)r + 8);
//! t = a - b;                                  __out4 = ...;
//! *(f32 *)((char *)p + 4) = t;                *(f32 *)((char *)p + 0) = __out0; ... + 4 ...
//! ```
//!
//! Every load then precedes every store, so the values are the ones the locals held. A second child types the pointers'
//! fields as members of a float record. An IDO 7.1 `-O2` cross product: 690 with the preloads, 26 with this, and the
//! rest is frame padding another family adds. Straight-line functions only.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "preloaded_float_inline";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn all(text: &str, pattern: &str) -> Vec<(usize, usize, Vec<String>)> {
    let chars = cs(text);
    let pattern = re_m(pattern);
    finditer(&pattern, &chars, 0, chars.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(&chars, m, i))).collect()))
        .collect()
}

/// Every whole use of `name` (a local or `local[i]`) replaced.
fn substitute(text: &str, name: &str, with: &str) -> String {
    let chars = cs(text);
    let tail = if name.ends_with(']') { "" } else { r"(?![\w\[])" };
    let word = re(&format!(r"(?<![\w.>]){}{tail}", s(&escape(&cs(name)))));
    let mut out = String::new();
    let mut at = 0;
    for m in finditer(&word, &chars, 0, chars.len()) {
        out.push_str(&s(&chars[at..m[0].unwrap()]));
        out.push_str(with);
        at = m[1].unwrap();
    }
    out.push_str(&s(&chars[at..]));
    out
}

const STORE: &str = r"^(\*\s*\(\s*\(\s*f32\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*[A-Za-z_]\w*\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\)|M2C_FIELD\(\s*[A-Za-z_]\w*\s*,\s*f32\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\))\s*=\s*(?:\(\s*f32\s*\)\s*)?(.+)$";

fn is_load(v: &str) -> bool {
    let v = v.trim();
    let patterns = [
        r"\A\*\s*\(\s*\(\s*f32\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*[A-Za-z_]\w*\s*\)\s*\+\s*\w+\s*\)\s*\)\Z",
        r"\A\(\s*\(\s*\w+\s*\*\s*\)\s*[A-Za-z_]\w*\s*\)\s*->\s*\w+\Z",
        r"\A[A-Za-z_]\w*\s*->\s*\w+\Z",
        r"\AM2C_FIELD\(\s*[A-Za-z_]\w*\s*,\s*f32\s*\*\s*,\s*\w+\s*\)\Z",
    ];
    patterns.iter().any(|p| !all(v, p).is_empty())
}

/// Whether the listing loads a float or word after it stored one: the source did not read everything first.
fn interleaved(asm: &str) -> bool {
    let op = |line: &str, names: &[&str]| line.split_whitespace().any(|w| names.contains(&w));
    let mut lines = asm.lines().skip_while(|l| !op(l, &["swc1"]));
    lines.next();
    lines.any(|l| op(l, &["lwc1"]))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if interleaved(&s(asm)) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let lo = part.opening + 1;
    let Some(hi) = source[..source.len().min(part.end + 1)].iter().rposition(|&c| c == '}').filter(|&c| c > lo) else { return vec![] };
    let body = s(&source[lo..hi]);
    if body.contains(['{', '}', '"']) || body.contains("/*") || body.contains("//") {
        return vec![];
    }
    let mut declarations = vec![];
    let mut statements: Vec<String> = vec![];
    for piece in body.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if statements.is_empty() && !all(piece, r"\A(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*[A-Za-z_]\w*(?:\[\d+\])?\Z").is_empty() {
            declarations.push(piece.to_string());
        } else {
            statements.push(piece.to_string());
        }
    }
    if statements.iter().any(|x| x.contains('(') && !all(x, r"\b(?:if|for|while|return|switch|goto)\b|(?<!M2C_FIELD)\b(?!M2C_FIELD\b)[A-Za-z_]\w*\s*\(").is_empty()) {
        return vec![];
    }
    // Loads inlined in order, so a copy of a loaded local carries the load on.
    let mut at = 0;
    let mut inlined = 0;
    while at < statements.len() {
        let found = all(&statements[at], r"\A([A-Za-z_]\w*(?:\[\d+\])?)\s*=(?!=)\s*(.+)\Z");
        if let Some((_, _, g)) = found.first() {
            let (local, value) = (g[0].clone(), g[1].trim().to_string());
            let assigned = statements.iter().filter(|x| !all(x, &format!(r"\A{}\s*=(?!=)", s(&escape(&cs(&local))))).is_empty()).count();
            if is_load(&value) && assigned == 1 {
                statements.remove(at);
                for later in statements.iter_mut() {
                    *later = substitute(later, &local, &value);
                }
                inlined += 1;
                continue;
            }
        }
        at += 1;
    }
    if inlined < 2 {
        return vec![];
    }
    let mut computed = vec![];
    let mut stores: Vec<(u64, String, String)> = vec![];
    for statement in &statements {
        match all(statement, STORE).first() {
            Some((_, _, g)) => {
                let offset = if g[1].is_empty() { &g[2] } else { &g[1] };
                let Some(offset) = offset.strip_prefix("0x").map_or_else(|| offset.parse().ok(), |h| u64::from_str_radix(h, 16).ok()) else { return vec![] };
                stores.push((offset, g[0].clone(), g[3].clone()));
            }
            None => computed.push(statement.clone()),
        }
    }
    if stores.len() < 2 {
        return vec![];
    }
    stores.sort_by_key(|x| x.0);
    let mut locals = vec![];
    let mut finals = vec![];
    for (offset, target, value) in &stores {
        // A value already in a local of its own keeps it, computed in the store's place.
        let held = computed.iter().position(|x| !all(x, &format!(r"\A{}\s*=(?!=)", s(&escape(&cs(value.trim()))))).is_empty());
        match held {
            Some(i) => {
                let statement = computed.remove(i);
                computed.push(statement);
                finals.push(format!("{target} = {}", value.trim()));
            }
            None => {
                let local = format!("__out{offset:X}");
                locals.push(format!("f32 {local}"));
                computed.push(format!("{local} = {value}"));
                finals.push(format!("{target} = {local}"));
            }
        }
    }
    let used = computed.iter().chain(&finals).cloned().collect::<Vec<_>>().join(";");
    let kept = declarations.iter().filter(|d| {
        let name = all(d, r"([A-Za-z_]\w*)(?:\[\d+\])?\Z").first().map(|m| m.2[0].clone()).unwrap_or_default();
        // Padding stays; a local nothing reads any more goes.
        name.contains("unused") || !all(&used, &format!(r"(?<![\w.>]){name}\b")).is_empty()
    });
    let lines: Vec<String> = kept.cloned().chain(locals).chain(computed).chain(finals).map(|x| format!("    {x};\n")).collect();
    let new_body = format!("\n{}", lines.concat());
    let plain = edit(source, &[(lo, hi, cs(&new_body))]);
    let mut out = vec![];
    // The pointers' fields as members of a float record.
    let field = r"\*\s*\(\s*\(\s*f32\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\)";
    let offset = |t: &str| t.strip_prefix("0x").map_or_else(|| t.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok());
    let found = all(&new_body, field);
    let mut offsets: Vec<u64> = found.iter().filter_map(|m| offset(&m.2[1])).collect();
    offsets.sort_unstable();
    offsets.dedup();
    if !offsets.is_empty() && offsets.iter().enumerate().all(|(i, o)| *o == 4 * i as u64) {
        let chars = cs(&new_body);
        let mut typed = String::new();
        let mut at = 0;
        for m in &found {
            typed.push_str(&s(&chars[at..m.0]));
            typed.push_str(&format!("((__repair_floats *){})->f{:X}", m.2[0], offset(&m.2[1]).unwrap_or(0)));
            at = m.1;
        }
        typed.push_str(&s(&chars[at..]));
        let members: String = offsets.iter().map(|o| format!(" f32 f{o:X};")).collect();
        let mut child = cs(&format!("typedef struct {{{members} }} __repair_floats;\n"));
        child.extend(edit(source, &[(lo, hi, cs(&typed))]));
        out.push((cs(FAMILY), child));
    }
    out.push((cs(FAMILY), plain));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preloaded_float_inline.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preloads_are_read_in_place_and_stores_go_last() {
        let src = "void f(void *p, void *q) {\n    f32 a;\n    f32 b;\n    f32 t;\n    a = *((f32 *) (((char *) q) + 0));\n    b = *((f32 *) (((char *) q) + 4));\n    *((f32 *) (((char *) p) + 0)) = (f32) (a * b);\n    t = a - b;\n    *((f32 *) (((char *) p) + 4)) = t;\n}\n";
        let stored_between = cs("lwc1 $f0, 0($a1)\nswc1 $f0, 0($a0)\nlwc1 $f2, 4($a1)\n");
        assert!(variants(&cs(src), &cs("f"), &stored_between).is_empty());
        let out = variants(&cs(src), &cs("f"), &cs("lwc1 $f0, 0($a1)\nswc1 $f0, 0($a0)\n"));
        assert_eq!(out.len(), 2);
        let txt = s(&out[0].1);
        assert!(txt.contains("__out0 = (((__repair_floats *)q)->f0 * ((__repair_floats *)q)->f4);"), "{txt}");
        assert!(txt.contains("((__repair_floats *)p)->f0 = __out0;\n    ((__repair_floats *)p)->f4 = t;\n}"), "{txt}");
        assert!(!txt.contains("f32 a;"), "{txt}");
    }
}
