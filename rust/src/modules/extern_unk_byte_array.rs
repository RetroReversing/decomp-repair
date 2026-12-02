//! An `extern M2C_UNK sym;` that m2c adds to byte offsets (`i + (j * 0x44) + &sym`), retyped as the byte
//! array the game indexed: `extern u8 sym[];` and every `&sym` written `sym`.
//!
//! m2c types an unknown symbol as a 4-byte `M2C_UNK`, so `x + &sym` scales `x` by four, while the target adds the
//! byte offset to the address as is (`addu v1, v1, a0; sb ... 4(v1)`). Seen in an N64 game's menu handler, where a
//! message log of 0x44-byte records and a table of 4-byte high-score names were both indexed this way; retyping the
//! two tables took 3,700 points off a 5,820-instruction function. Unlike `extern_unk_addr_plus_offset_to_s8` (a
//! constant offset, cast in place), the offsets here are computed, and the declaration is what was wrong.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_unk_byte_array",
    families: &["extern_unk_byte_array"],
    needs: &["source", "name"],
    order: 178,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `&sym` is the right operand of a `+` somewhere: `expr + &sym`.
fn added_as_base(source: &[char], sym: &[char]) -> bool {
    let n = sym.len();
    let mut i = 0;
    while i + n < source.len() {
        if source[i] == '&' && source[i + 1..i + 1 + n] == *sym && !source.get(i + 1 + n).map_or(false, |c| is_ident(*c)) {
            let mut j = i;
            while j > 0 && source[j - 1] == ' ' {
                j -= 1;
            }
            if j > 0 && source[j - 1] == '+' {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn retype(source: &[char], sym: &[char], decl: (usize, usize)) -> Vec<char> {
    let n = sym.len();
    let mut out: Vec<char> = Vec::with_capacity(source.len());
    let mut i = 0;
    while i < source.len() {
        if i == decl.0 {
            out.extend(cs(&format!("extern u8 {}[];", sym.iter().collect::<String>())));
            i = decl.1;
            continue;
        }
        if source[i] == '&'
            && i + 1 + n <= source.len()
            && source[i + 1..i + 1 + n] == *sym
            && !source.get(i + 1 + n).map_or(false, |c| is_ident(*c))
            && source.get(i + 1).is_some()
        {
            out.extend_from_slice(sym);
            i += 1 + n;
            continue;
        }
        out.push(source[i]);
        i += 1;
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let decl_rx = re(r"extern\s+M2C_UNK\s+([A-Za-z_][A-Za-z0-9_]*)\s*;");
    let mut patched = source.to_vec();
    let mut changed = false;
    loop {
        let decls = finditer(&decl_rx, &patched, 0, patched.len());
        let mut next = None;
        for m in &decls {
            let sym: Vec<char> = group(&patched, m, 1).to_vec();
            if added_as_base(&patched, &sym) {
                next = Some((sym, (m[0].unwrap(), m[1].unwrap())));
                break;
            }
        }
        match next {
            Some((sym, span)) => {
                patched = retype(&patched, &sym, span);
                changed = true;
            }
            None => break,
        }
    }
    if !changed || patched == source {
        return vec![];
    }
    vec![(cs("extern_unk_byte_array"), patched)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_unk_byte_array.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retypes_symbol_added_to_byte_offsets() {
        let src = cs("extern M2C_UNK sLog;\nextern M2C_UNK sOther;\nvoid f(void) {\n    M2C_FIELD((D_1 + (D_2 * 0x44) + &sLog), s8 *, 4) = 0x41;\n    g(&sLog, &sOther);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("extern u8 sLog[];"));
        assert!(txt.contains("(D_2 * 0x44) + sLog)"));
        assert!(txt.contains("g(sLog, &sOther)"));
        assert!(txt.contains("extern M2C_UNK sOther;"));
    }

    #[test]
    fn leaves_symbol_only_passed_by_address() {
        let src = cs("extern M2C_UNK sLog;\nvoid f(void) { g(&sLog); h(&sLogX + 1); }\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
