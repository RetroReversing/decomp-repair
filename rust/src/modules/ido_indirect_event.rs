//! ido_indirect_event.py: an IDO callback's adjusted receiver and address-taken event word.
//!
//! `None` / `ni` (keep the Python): `abi_register_names` or `normalized_integer_lines` hand over, or a matched number is one
//! Python's `integer` / `int` rejects or one that does not fit an `i128`.
use super::escape;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::{abi_register_names, normalized_integer_lines};
use super::mips_returns::instructions;
use super::pattern_repairs::{contains, group, py_int, re, span};
use super::wave6m_util::*;

/// `_target(asm)`: the event number text when `asm` is the measured callback, `Err(())` where Python's helpers hand over.
fn target(asm: &[char]) -> Result<Option<Text>, ()> {
    if !contains(asm, "jalr") || !contains(asm, "lh") {
        return Ok(None);
    }
    let abi = abi_register_names(asm).ok_or(())?;
    let lines = normalized_integer_lines(&instructions(&abi)).ok_or(())?;
    let text = join_lines(&lines);
    let p = r"addiu \$sp, \$sp, -56\naddiu \$t6, \$zero, (\d+)\nsw \$ra, 20\(\$sp\)\nsw \$t6, 44\(\$sp\)\nlw \$t7, 68\(\$a0\)\nsll \$t8, \$a1, 2\nsubu \$t8, \$t8, \$a1\nsll \$t8, \$t8, 5\naddu \$t9, \$t7, \$t8\nlw \$v1, (?:0)?\(\$t9\)\naddiu \$a1, \$sp, 44\nlw \$v0, 40\(\$v1\)\nlw \$t9, 44\(\$v0\)\nlh \$t0, 40\(\$v0\)\njalr \$t9\naddu \$a0, \$t0, \$v1\nlw \$ra, 20\(\$sp\)\naddiu \$sp, \$sp, 56\njr \$ra\nnop";
    Ok(re(&format!(r"(?:{p})\Z")).match_at(&text, 0).map(|m| group(&text, &m, 1).to_vec()))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    target(asm).ok().map(|t| t.is_some())
}

/// `rewrite(source, name, asm, header='')`: `Some(None)` is Python's `None`, `None` keeps the Python.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    if !contains(source, "M2C_FIELD") {
        return Some(None);
    }
    let Some(t_event) = target(asm).ok()? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let closing: isize = part.clean[part.opening..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}').map_or(-1, |i| (i + part.opening) as isize);
    let a = part.opening + 1;
    let b = if closing >= 0 { closing as usize } else { part.clean.len().saturating_sub(1) };
    let inner: Text = if a < b { part.clean[a..b].to_vec() } else { vec![] };
    let squeezed = squeeze_ws(&inner);
    let p = format!(
        r"s32 ({IDENT}); void \*({IDENT}); void \*({IDENT}); \1 = ({NUMBER}); \3 = \*\(M2C_FIELD\(({IDENT}), s32 \*, 0x44\) \+ \(({IDENT}) \* 0x60\)\); \2 = M2C_FIELD\(\3, void \*\*, 0x28\); M2C_FIELD\(\2, M2C_UNK \(\*\*\)\(void \*, s32 \*\), 0x2C\)\(M2C_FIELD\(\2, s16 \*, 0x28\) \+ \3, &\1\);"
    );
    let Some(draft) = re(&format!(r"(?:{p})\Z")).match_at(&squeezed, 0) else { return Some(None) };
    let g = |k: usize| group(&squeezed, &draft, k);
    let (event_slot, method, object, event, owner, index) = (g(1), g(2), g(3), g(4), g(5), g(6));
    let ev = integer(event)?;
    let tv = py_int(&t_event, 10)?;
    if ev != tv || tv > 32767 {
        return Some(None);
    }
    let nm: String = escape(name).iter().collect();
    if re(&format!(r"\b{nm}\s*\(")).search(header, 0).is_some() {
        return Some(None);
    }
    let both = cat(&[source, header]);
    if contains(&both, "__m2c_event_") {
        return Some(None);
    }
    let set = [owner, index, object, method, event_slot];
    for i in 0..5 {
        for j in 0..i {
            if set[i] == set[j] {
                return Some(None);
            }
        }
    }
    let (on, ix): (String, String) = (escape(owner).iter().collect(), escape(index).iter().collect());
    let sig_re = re(&format!(r"\bvoid\s+{nm}\(void \*{on}, s32 {ix}\)\s*$"));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Some(None) };
    let text = cat(&[
        &chars("void "),
        name,
        &chars("(int **"),
        owner,
        &chars(", int "),
        index,
        &chars(") {\n    int __m2c_event_before[2];\n    int __m2c_event_value = "),
        event,
        &chars(";\n    int __m2c_event_after[1];\n    char *__m2c_event_adjustment;\n    int *__m2c_event_object;\n    int *__m2c_event_method;\n    __m2c_event_object = *(int **)((char *)"),
        owner,
        &chars("[17] + "),
        index,
        &chars(
            " * 96);\n    __m2c_event_method = (int *)__m2c_event_object[10];\n    __m2c_event_adjustment = (char *)__m2c_event_method + 40;\n    if (__m2c_event_method) {}\n    ((void (*)(int, int *))(__m2c_event_method[11]))(\n        (int)__m2c_event_object + *(short *)__m2c_event_adjustment, &__m2c_event_value);\n}",
        ),
    ]);
    let (s0, _) = span(&sig, 0);
    let end = (closing + 1).max(0) as usize;
    Some(Some(edit(source, &[(s0, end, text)])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_indirect_event.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "ido_indirect_event.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |v| opt(v, |t| s(&t))))
        }
        _ => None,
    }
}
