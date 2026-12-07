//! An m2c virtual call through a cfront-style vtable (each entry an `s16` this-adjustment, a pad and the method
//! pointer), with the vtable pointer held in a temporary, written as one indexed vtable-entry record read twice:
//! `t = M2C_FIELD(o, M2C_UNK **, OFF); M2C_FIELD(t, F, K + 4)(M2C_FIELD(t, s16 *, K) + base, args);` becomes
//! `M2C_FIELD(o, M2C_VTableEntry **, OFF)[K / 8].fn(base + M2C_FIELD(o, M2C_VTableEntry **, OFF)[K / 8].off, args);`
//! and the temporary goes.
//!
//! Why (a hypothesis from the measured case, not traced in the compiler): under IDO every declared local costs a
//! stack slot, so m2c's vtable temporaries grow the frame; and the record index reads the vtable pointer as its own
//! expression, which IDO's allocator gives `$v0` where the temporary got `$v1`.
//!
//! Case: an 83-instruction IDO 7.1 -O2 N64 object initialiser with four such calls: frame 0x80 -> 0x70 and the base
//! register `$v1` -> `$v0` in one step (19 -> 0). Inlining the temporaries alone (raw offsets) fixed only the frame
//! (30), so all calls are rewritten in one child.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cfront_vtable_entry_call",
    families: &["cfront_vtable_entry_call"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cfront_vtable_entry_call";
const TYPEDEF: &str = "typedef struct { s16 off; s16 pad; void (*fn)(); } M2C_VTableEntry;\n";

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn words(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = text[from..].find(word) {
        let at = from + p;
        let end = at + word.len();
        if (at == 0 || !is_ident(b[at - 1])) && (end == b.len() || !is_ident(b[end])) {
            out.push(at);
        }
        from = end;
    }
    out
}

/// Index of the `)` closing the `(` at `open`.
fn closing(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// End of the top-level argument starting at `from` (a `,` or the closing `)` at depth 0).
fn arg_end(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(i),
            b')' => depth -= 1,
            b',' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// One rewrite in `body`: returns the new body, or None when no temporary fits.
fn rewrite_one(body: &str) -> Option<String> {
    for (ls, line) in line_starts(body) {
        let t = line.trim();
        let Some(eq) = t.find(" = M2C_FIELD(") else { continue };
        let temp = &t[..eq];
        if temp.is_empty() || !temp.bytes().all(is_ident) {
            continue;
        }
        let inner = &t[eq + " = M2C_FIELD(".len()..];
        let Some(inner) = inner.strip_suffix(");") else { continue };
        let parts: Vec<&str> = inner.split(", ").collect();
        if parts.len() != 3 || parts[1] != "M2C_UNK **" || !parts[0].bytes().all(is_ident) {
            continue;
        }
        let (obj, off) = (parts[0], parts[2]);
        let uses = words(body, temp);
        let head = format!("M2C_FIELD({temp}, ");
        let calls: Vec<usize> = uses.iter().copied().filter(|&u| body[..u].ends_with("M2C_FIELD(")).collect();
        // Exactly: the declaration (maybe), the assignment and the two reads of one call.
        let call_at = match calls.first() {
            Some(&u) => u - "M2C_FIELD(".len(),
            None => continue,
        };
        if !body[call_at..].starts_with(&head) {
            continue;
        }
        let b = body.as_bytes();
        let Some(fclose) = closing(b, call_at + "M2C_FIELD".len()) else { continue };
        let Some(k4) = body[call_at..fclose].rsplit(", ").next().and_then(number) else { continue };
        if b.get(fclose + 1) != Some(&b'(') {
            continue;
        }
        let args = fclose + 2;
        let adj = format!("M2C_FIELD({temp}, s16 *, ");
        if !body[args..].starts_with(&adj) {
            continue;
        }
        let Some(aclose) = closing(b, args + "M2C_FIELD".len()) else { continue };
        let Some(k) = number(&body[args + adj.len()..aclose]) else { continue };
        if k4 != k + 4 || k % 8 != 0 || !body[aclose + 1..].starts_with(" + ") {
            continue;
        }
        let rest_at = aclose + 4;
        let Some(rest_end) = arg_end(b, rest_at) else { continue };
        let assign_end = ls + line.len();
        let others: Vec<usize> = uses.iter().copied().filter(|&u| u != call_at + "M2C_FIELD(".len() && u != args + "M2C_FIELD(".len() && !(u >= ls && u < assign_end)).collect();
        // Any other use must be the declaration line, before the assignment.
        let mut decl = None;
        let mut ok = true;
        for &u in &others {
            let s = body[..u].rfind('\n').map_or(0, |p| p + 1);
            let e = body[u..].find('\n').map_or(body.len(), |p| u + p);
            let l = body[s..e].trim();
            if u < ls && l.ends_with(&format!("{temp};")) && !l.contains('=') && !l.contains('(') {
                decl = Some((s, (e + 1).min(body.len())));
            } else {
                ok = false;
            }
        }
        if !ok || call_at < assign_end {
            continue;
        }
        let entry = format!("M2C_FIELD({obj}, M2C_VTableEntry **, {off})[{}]", k / 8);
        let rest = &body[rest_at..rest_end];
        let mut out = String::new();
        let mut cut = vec![(ls, (assign_end + 1).min(body.len()), String::new()), (call_at, rest_end, format!("{entry}.fn({rest} + {entry}.off"))];
        if let Some((s, e)) = decl {
            cut.push((s, e, String::new()));
        }
        cut.sort_by_key(|c| c.0);
        let mut at = 0;
        for (s, e, r) in cut {
            out.push_str(&body[at..s]);
            out.push_str(&r);
            at = e;
        }
        out.push_str(&body[at..]);
        return Some(out);
    }
    None
}

fn line_starts(body: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    for l in body.split('\n') {
        out.push((at, l));
        at += l.len() + 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let src: String = source.iter().collect();
    let fs_b = source[..fs].iter().collect::<String>().len();
    let fe_b = fs_b + source[fs..fe].iter().collect::<String>().len();
    let mut body = src[fs_b..fe_b].to_string();
    let mut changed = false;
    for _ in 0..32 {
        match rewrite_one(&body) {
            Some(next) => {
                body = next;
                changed = true;
            }
            None => break,
        }
    }
    if !changed {
        return vec![];
    }
    let line_start = src[..fs_b].rfind('\n').map_or(0, |p| p + 1);
    let mut out = String::new();
    out.push_str(&src[..line_start]);
    if !src.contains("M2C_VTableEntry;") {
        out.push_str(TYPEDEF);
    }
    out.push_str(&src[line_start..fs_b]);
    out.push_str(&body);
    out.push_str(&src[fe_b..]);
    vec![(cs(FAMILY), out.chars().collect())]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cfront_vtable_entry_call.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void g(void *);\nvoid f(u8 *arg0) {\n    void *temp_s1;\n    void *temp_v0_2;\n    void *temp_v0_3;\n\n\
    temp_v0_2 = M2C_FIELD(arg0, M2C_UNK **, 0x27C);\n    temp_s1 = arg0 + 0x1A4;\n    M2C_FIELD(arg0, M2C_UNK **, 0xC) = temp_s1;\n\
    M2C_FIELD(temp_v0_2, M2C_UNK (**)(void *, M2C_UNK), 0x24)(M2C_FIELD(temp_v0_2, s16 *, 0x20) + arg0 + 0x1A4, 1);\n\
    g(temp_s1);\n    temp_v0_3 = M2C_FIELD(arg0, M2C_UNK **, 0x1A0);\n\
    M2C_FIELD(temp_v0_3, M2C_UNK (**)(void *, M2C_UNK), 0xBC)(M2C_FIELD(temp_v0_3, s16 *, 0xB8) + arg0, 0x20);\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn every_vtable_temporary_becomes_an_entry_read_in_one_child() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(t.starts_with("void g(void *);\ntypedef struct { s16 off; s16 pad; void (*fn)(); } M2C_VTableEntry;\nvoid f("), "{t}");
        assert!(t.contains("M2C_FIELD(arg0, M2C_VTableEntry **, 0x27C)[4].fn(arg0 + 0x1A4 + M2C_FIELD(arg0, M2C_VTableEntry **, 0x27C)[4].off, 1);\n"), "{t}");
        assert!(t.contains("M2C_FIELD(arg0, M2C_VTableEntry **, 0x1A0)[23].fn(arg0 + M2C_FIELD(arg0, M2C_VTableEntry **, 0x1A0)[23].off, 0x20);"), "{t}");
        assert!(!t.contains("temp_v0"), "{t}");
        assert!(t.contains("    void *temp_s1;\n") && t.contains("g(temp_s1);"), "{t}");
    }

    #[test]
    fn leaves_a_temporary_with_other_uses_alone() {
        let src = "void f(u8 *arg0) {\n    void *t;\n    t = M2C_FIELD(arg0, M2C_UNK **, 0x10);\n\
    M2C_FIELD(t, M2C_UNK (**)(void *), 0x24)(M2C_FIELD(t, s16 *, 0x20) + arg0);\n    M2C_FIELD(t, s32 *, 0) = 1;\n}\n";
        assert!(texts(src).is_empty());
    }
}
