//! Rust-only repair: two neighbouring halfwords of a record, both spilled to word frame slots and one never read
//! again: the source read them through two inline getters with out-parameters, `gw(p, &w); gh(p, &h);`. m2c shows
//! one as `t = M2C_FIELD(r, s16 *, 0xA); w = (s32) t;` and the other as a later read of its neighbour off the same
//! `r`, often as a call argument.
//!
//! An SN GCC 2.7.2 (`-O2`) function: 365 with one struct local, 105 with scalars and one getter filling both, 0 with
//! two getters.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 194,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inline_pair_getters";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn all(clean: &[char], pattern: &str, lo: usize, hi: usize) -> Vec<(usize, usize, Vec<String>)> {
    let pattern = re_m(pattern);
    finditer(&pattern, clean, lo, hi)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(clean, m, i))).collect()))
        .collect()
}

fn number(t: &str) -> Option<i64> {
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let read = r"M2C_FIELD\(\s*([A-Za-z_]\w*)\s*,\s*s16\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)";
    let mut out = vec![];
    let held = format!(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*{read}\s*;\s*\n[ \t]*([A-Za-z_]\w*)\s*=\s*(?:\(\s*s32\s*\)\s*)?\2\s*;[ \t]*\n");
    for (start, end, g) in all(clean, &held, lo, hi) {
        let (indent, temp, record, offset, local) = (&g[0], &g[1], &g[2], &g[3], &g[4]);
        let Some(offset) = number(offset) else { continue };
        let other = all(clean, &format!(r"(?:\(\s*s32\s*\)\s*)?{read}"), end, hi)
            .into_iter()
            .find(|m| &m.2[0] == record && number(&m.2[1]).is_some_and(|k| (k - offset).abs() == 2));
        let Some(other) = other else { continue };
        let Some(second) = number(&other.2[1]) else { continue };
        // The record's address as the source wrote it, when it was held in a local just before.
        let origin = all(clean, &format!(r"^[ \t]*{record}\s*=\s*([^;\n]+?)\s*;[ \t]*\n"), lo, start).pop().filter(|m| {
            all(clean, &format!(r"(?<![\w.>]){record}\b"), lo, hi).len() == 4 && m.1 == start
        });
        let base = origin.as_ref().map_or(record.clone(), |m| s(&source[m.0..m.1]).split_once('=').map_or(record.clone(), |x| x.1.trim().trim_end_matches(';').trim().to_string()));
        let pair = format!("__pair_{second:X}");
        let getter = |k: i64| format!("__repair_get_{k:X}");
        let mut order = [(offset, local.clone()), (second, pair.clone())];
        order.sort();
        let calls: String = order.iter().map(|(k, v)| format!("{indent}{}((void *){base}, &{v});\n", getter(*k))).collect();
        let helpers: String = order
            .iter()
            // A struct member, not byte arithmetic: only the member read compiles as the source's did.
            .map(|(k, _)| format!("static inline void {}(void *p, s32 *v) {{ *v = ((struct {{ u8 pad[{k:#x}]; s16 f; }} *)p)->f; }}\n", getter(*k)))
            .collect();
        let mut edits: Vec<Edit> = vec![(start, end, cs(&calls)), (other.0, other.1, cs(&pair))];
        if let Some(m) = &origin {
            edits.push((m.0, m.1, vec![]));
            edits.extend(all(clean, &format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{record}[ \t]*;[ \t]*\n"), lo, m.0).iter().map(|d| (d.0, d.1, vec![])));
        }
        for u in all(clean, &format!(r"(?<![\w.>]){temp}\b"), end, hi) {
            edits.push((u.0, u.1, cs(local)));
        }
        edits.extend(all(clean, &format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{temp}[ \t]*;[ \t]*\n"), lo, start).iter().map(|d| (d.0, d.1, vec![])));
        edits.push((lo, lo, cs(&format!("\n    s32 {pair};"))));
        // The helpers go above the function.
        let paren = clean[..part.opening].iter().rposition(|&c| c == ')').unwrap_or(0);
        let top = clean[..paren].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        edits.push((top, top, cs(&helpers)));
        let child = edit(source, &edits);
        // The unread one was often m2c's extra call argument: `f(x, pair)` was `f(x)`.
        let text = s(&child);
        let dropped = text.replace(&format!(", {pair});"), ");");
        if dropped != text {
            // The callee's prototype loses the same argument.
            let call = format!(r"([A-Za-z_]\w*)\s*\([^;\n]*,\s*{pair}\s*\)\s*;");
            let mut fixed = cs(&dropped);
            if let Some(callee) = all(&child, &call, 0, child.len()).first().map(|m| m.2[0].clone()) {
                let prototype = format!(r"^[^\n=;]*\b{callee}\s*\([^();]*(,\s*[^,();]+)\)\s*;");
                let pattern = re_m(&prototype);
                if let Some(m) = finditer(&pattern, &fixed, 0, fixed.len()).first() {
                    let (from, to) = (m[2].unwrap(), m[3].unwrap());
                    fixed.drain(from..to);
                }
            }
            out.push((cs(FAMILY), fixed));
        }
        out.push((cs(FAMILY), child));
        break;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_pair_getters.variants" => {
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
    fn neighbouring_halfwords_are_read_by_two_getters() {
        let src = "void f(void *a) {\n    s32 w;\n    s16 t;\n    s32 r;\n\n    r = M2C_FIELD(a, s32 *, 0x30);\n    t = M2C_FIELD(r, s16 *, 0xA);\n    w = (s32) t;\n    g(t * 4, (s32) M2C_FIELD(r, s16 *, 8));\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 2);
        assert!(s(&out[0].1).contains("g(w * 4);"));
        let txt = s(&out[1].1);
        assert!(txt.contains("__repair_get_8((void *)M2C_FIELD(a, s32 *, 0x30), &__pair_8);\n    __repair_get_A((void *)M2C_FIELD(a, s32 *, 0x30), &w);"), "{txt}");
        assert!(txt.contains("g(w * 4, __pair_8);") && !txt.contains("s16 t;") && !txt.contains("s32 r;"), "{txt}");
    }
}
