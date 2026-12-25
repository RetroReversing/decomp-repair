//! Rust-only repair: m2c's byte buffer for a frame array (`u8 sp[256];`) and the `spNN` scalars at the start of other
//! frame arrays, read as `M2C_FIELD((sp + i * w), T *, K)`, declared as typed arrays with plain subscripts.
//!
//! m2c does not know where a frame array ends. It names the element at a fixed offset (`spNN`), passes `&spNN` to the
//! callee that fills it, and reaches an element by index as `sp` plus a scaled index plus the offset. The access says the
//! element's type (`w` bytes) and its frame offset; the array it belongs to starts at the last home at or below that
//! offset (offset 0 is the buffer itself), or at a home at most one element above it (`a[n - 1]`). It ends at the next
//! home that is not one of its own elements: a scalar that is only read, never set and never address-taken, lies inside
//! the array it follows. The last array of the frame ends where the saved registers begin (`sw $s0, N($sp)`).
//!
//! Cases: an IDO -O1 spline solver with two `f32[189]` frame arrays read through `sp + i * 4`, and a KMC GCC 2.7.2 track
//! probe whose `u16[16]` a callee fills.
//!
//! Faithfulness: every access to `sp` must be understood (a constant or scaled index, elements of one type per array),
//! and nothing of the buffer may be left, or there is no child.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_stack_buffer_arrays",
    families: &["m2c_stack_buffer_arrays"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_stack_buffer_arrays";

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "f64" => Some(8),
        _ => None,
    }
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// The lowest frame offset the prologue saves a register at: where the locals end.
fn save_area(asm: &[char]) -> Option<i64> {
    let asm = text(asm);
    let mut low: Option<i64> = None;
    for line in asm.lines() {
        let line = match line.rfind("*/") {
            Some(k) => &line[k + 2..],
            None => line,
        };
        let mut parts = line.split_whitespace();
        let op = parts.next().unwrap_or("");
        let rest: String = parts.collect();
        if !matches!(op, "sw" | "sdc1" | "swc1" | "sd") {
            continue;
        }
        let Some((reg, place)) = rest.split_once(',') else { continue };
        let saved = matches!(reg, "$ra" | "$s0" | "$s1" | "$s2" | "$s3" | "$s4" | "$s5" | "$s6" | "$s7" | "$fp" | "$s8");
        let Some(off) = place.strip_suffix("($sp)").and_then(number) else { continue };
        if saved && !low.is_some_and(|l| l <= off) {
            low = Some(off);
        }
    }
    low
}

struct Home {
    name: String,
    /// The whole declaration line's span in the source.
    decl: (usize, usize),
    ty: String,
    count: Option<i64>,
}

struct Access {
    span: (usize, usize),
    ty: String,
    /// Frame offset of the constant part.
    at: i64,
    /// The index expression, before scaling by the element's width.
    index: Option<String>,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    build(source, name, asm).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    // The buffer and the named homes.
    let buffers = all(r"(?m)^[ \t]*(?:u8|s8) sp\[(?:0x[0-9A-Fa-f]+|\d+)\];[ \t]*\n");
    if buffers.len() != 1 {
        return None;
    }
    let buffer = (buffers[0][0]?, buffers[0][1]?);
    let mut homes: BTreeMap<i64, Home> = BTreeMap::new();
    for m in all(&format!(r"(?m)^[ \t]*(?P<t>{IDENT})[ \t]+(?P<n>sp[0-9A-F]+)(?:\[(?P<c>0x[0-9A-Fa-f]+|\d+)\])?;[ \t]*\n")) {
        let n = text(group(clean, &m, 2));
        let offset = i64::from_str_radix(&n[2..], 16).ok()?;
        let count = m[6].and_then(|_| number(&text(group(clean, &m, 3))));
        homes.insert(offset, Home { name: n, decl: (m[0]?, m[1]?), ty: text(group(clean, &m, 1)), count });
    }
    // Names that are `sp` plus something: `v = x + sp;`.
    let mut aliases: BTreeMap<String, (String, (usize, usize))> = BTreeMap::new();
    for m in all(&format!(r"(?m)^[ \t]*(?P<v>{IDENT}) = (?:(?P<a>{IDENT}) \+ sp|sp \+ (?P<b>{IDENT}));[ \t]*\n")) {
        let e = if m[4].is_some() { text(group(clean, &m, 2)) } else { text(group(clean, &m, 3)) };
        if aliases.insert(text(group(clean, &m, 1)), (e, (m[0]?, m[1]?))).is_some() {
            return None;
        }
    }
    // `t = i * 4;` standing for the scaled index: the last such line above the access.
    let mut dead: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut scaled = |expr: &str, at: usize, w: i64| -> Option<String> {
        let direct = re(&format!(r"^\s*\(?\s*({IDENT})\s*\*\s*{w}\s*\)?\s*$"));
        let chars = cs(expr);
        if let Some(m) = direct.search(&chars, 0) {
            return Some(text(group(&chars, &m, 1)));
        }
        re(&format!(r"^{IDENT}$")).search(&chars, 0)?;
        let set = re(&format!(r"(?m)^[ \t]*{expr} = ({IDENT}) \* {w};[ \t]*\n"));
        let m = finditer(&set, clean, start, at).pop()?;
        let index = text(group(clean, &m, 1));
        // (the index must still be the same value at the access)
        let moved = re(&format!(r"\b{index}\s*(?:=(?!=)|\+\+|--|[-+*/]=)"));
        if moved.search(slice(clean, m[1]?, at), 0).is_some() {
            return None;
        }
        dead.insert((m[0]?, m[1]?));
        Some(index)
    };
    let mut accesses: Vec<Access> = vec![];
    let field = format!(
        r"M2C_FIELD\(\s*(?:(?P<plain>sp)|\(\s*sp \+ (?P<e>[^()]+|\([^()]*\))\s*\)|&sp(?P<home>[0-9A-F]+)|(?P<alias>{IDENT}))\s*,\s*(?P<ty>[suf](?:8|16|32|64))\s*\*\s*,\s*(?P<k>0x[0-9A-Fa-f]+|\d+)\s*\)"
    );
    for m in all(&field) {
        let get = |k: usize| m[2 * k].map(|_| text(group(clean, &m, k)));
        let ty = get(5)?;
        let w = width(&ty)?;
        let k = number(&get(6)?)?;
        let (base, expr) = if get(1).is_some() {
            (0, None)
        } else if let Some(e) = get(2) {
            (0, Some(e))
        } else if let Some(h) = get(3) {
            (i64::from_str_radix(&h, 16).ok()?, None)
        } else {
            let Some((e, _)) = aliases.get(&get(4)?) else { continue };
            (0, Some(e.clone()))
        };
        let index = match expr {
            Some(e) => Some(scaled(&e, m[0]?, w)?),
            None => None,
        };
        accesses.push(Access { span: (m[0]?, m[1]?), ty, at: base + k, index });
    }
    // `*(sp + t)`: m2c's byte type says nothing, so the element is the one the other indexed reads have.
    let typed: BTreeSet<String> = accesses.iter().filter(|a| a.index.is_some()).map(|a| a.ty.clone()).collect();
    for m in all(&format!(r"\*\(\s*sp \+ (?P<e>{IDENT})\s*\)")) {
        if typed.len() != 1 {
            return None;
        }
        let ty = typed.iter().next()?.clone();
        let index = scaled(&text(group(clean, &m, 1)), m[0]?, width(&ty)?)?;
        accesses.push(Access { span: (m[0]?, m[1]?), ty, at: 0, index: Some(index) });
    }
    if !accesses.iter().any(|a| a.index.is_some()) {
        return None;
    }
    // Which array each access falls in: its start, then its element type.
    let mut arrays: BTreeMap<i64, String> = BTreeMap::new();
    let mut placed: Vec<i64> = vec![];
    for a in &accesses {
        let w = width(&a.ty)?;
        let below = homes.range(..=a.at).next_back();
        let inside = below.filter(|(&h, home)| a.at < h + home.count.unwrap_or(1) * width(&home.ty).unwrap_or(4));
        let above = homes.range(a.at + 1..).next().filter(|(&h, _)| h - a.at <= w);
        let begin = match (inside, above) {
            (Some((&h, _)), _) => h,
            (None, Some((&h, _))) if a.index.is_some() => h,
            // past a home's declared extent: the buffer itself, unless a home of this type starts an array there
            _ => match below {
                Some((&h, home)) if home.ty == a.ty || home.ty.starts_with("M2C_UNK") => h,
                _ => 0,
            },
        };
        if (a.at - begin) % w != 0 {
            return None;
        }
        if let Some(home) = homes.get(&begin) {
            if !home.ty.starts_with("M2C_UNK") && home.ty != a.ty {
                return None;
            }
        }
        if arrays.insert(begin, a.ty.clone()).is_some_and(|t| t != a.ty) {
            return None;
        }
        placed.push(begin);
    }
    // Where each array ends; the scalars it takes in.
    let save = save_area(asm);
    let body = part.body();
    let only_read = |n: &str| {
        let set = re(&format!(r"(?&)\s*{n}\b|\b{n}\s*(?:=(?!=)|\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*{n}\b"));
        set.search(body, 0).is_none()
    };
    let mut absorbed: BTreeMap<i64, i64> = BTreeMap::new();
    let mut counts: BTreeMap<i64, i64> = BTreeMap::new();
    for (&at, ty) in &arrays {
        let w = width(ty)?;
        let mut stop = None;
        for (&h, home) in homes.range(at + 1..) {
            if !arrays.contains_key(&h) && home.count.is_none() && only_read(&home.name) && (h - at) % w == 0 {
                absorbed.insert(h, at);
            } else {
                stop = Some(h);
                break;
            }
        }
        let next_array = arrays.range(at + 1..).next().map(|(&h, _)| h);
        let stop = [stop, next_array, save].into_iter().flatten().min()?;
        if stop <= at || (stop - at) / w < 2 {
            return None;
        }
        counts.insert(at, (stop - at) / w);
    }
    absorbed.retain(|&h, at| h < *at + counts[at] * width(&arrays[at]).unwrap_or(4));
    let named = |at: i64| homes.get(&at).map(|h| h.name.clone()).unwrap_or_else(|| "sp0".to_string());
    let element = |at: i64, offset: i64, index: &Option<String>| -> Option<String> {
        let n = (offset - at) / width(&arrays[&at])?;
        let sub = match index {
            None => n.to_string(),
            Some(i) if n == 0 => i.clone(),
            Some(i) if n < 0 => format!("{i} - {}", -n),
            Some(i) => format!("{i} + {n}"),
        };
        Some(format!("{}[{sub}]", named(at)))
    };
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (a, &at) in accesses.iter().zip(&placed) {
        edits.push((a.span.0, a.span.1, cs(&element(at, a.at, &a.index)?)));
    }
    let taken: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).chain(homes.values().map(|h| h.decl)).collect();
    let free = |s: usize| !taken.iter().any(|&(a, b)| a <= s && s < b);
    // Bare uses of the homes: `&spNN` is the array, `spNN` its first element, an absorbed scalar one of the others.
    for (&h, home) in &homes {
        let at = if arrays.contains_key(&h) { h } else if let Some(&at) = absorbed.get(&h) { at } else { continue };
        for m in all(&format!(r"(?P<amp>&\s*)?\b{}\b", text(&escape(&cs(&home.name))))) {
            let (s, e) = (m[0]?, m[1]?);
            if !free(s) {
                continue;
            }
            if m[2].is_some() {
                if h != at {
                    return None;
                }
                edits.push((s, e, cs(&home.name)));
            } else if home.count.is_none() {
                edits.push((s, e, cs(&element(at, h, &None)?)));
            }
        }
    }
    // Declarations: each array where its home was, the buffer's own after the lowest home.
    for (&at, ty) in &arrays {
        if let Some(home) = homes.get(&at) {
            edits.push((home.decl.0, home.decl.1, cs(&format!("    {ty} {}[{}];\n", home.name, counts[&at]))));
        }
    }
    for &h in absorbed.keys() {
        edits.push((homes[&h].decl.0, homes[&h].decl.1, vec![]));
    }
    edits.push((buffer.0, buffer.1, vec![]));
    if arrays.contains_key(&0) && !homes.contains_key(&0) {
        let after = homes.values().map(|h| h.decl.1).max().unwrap_or(buffer.1);
        edits.push((after, after, cs(&format!("    {} sp0[{}];\n", arrays[&0], counts[&0]))));
    }
    // The scaled offsets and aliases that nothing else reads go with their accesses.
    let spans: Vec<(usize, usize)> = dead.iter().copied().chain(aliases.values().map(|a| a.1)).collect();
    for &(s, e) in &spans {
        let line = slice(clean, s, e);
        let m = re(&format!(r"({IDENT}) =")).search(line, 0)?;
        let v = text(group(line, &m, 1));
        let unread = all(&format!(r"\b{v}\b")).iter().all(|u| {
            let p = u[0].unwrap_or(0);
            spans.iter().any(|&(a, b)| a <= p && p < b)
                || edits.iter().any(|&(a, b, _)| a <= p && p < b)
                || re(&format!(r"^{v};")).search(slice(clean, p, end), 0).is_some()
        });
        if unread {
            edits.push((s, e, vec![]));
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let mut last = 0;
    for e in &edits {
        if e.0 < last {
            return None;
        }
        last = e.1;
    }
    let out = edit(source, &edits);
    // Nothing may be left of the buffer.
    let left = view(&out, name)?;
    if re(r"\bsp\b").search(left.body(), 0).is_some() {
        return None;
    }
    (out != source).then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    if name != "m2c_stack_buffer_arrays.variants" {
        return None;
    }
    Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> String {
        variants(&cs(src), &cs("f"), &cs(asm)).first().map(|(_, t)| text(t)).unwrap_or_default()
    }

    #[test]
    fn two_arrays_read_through_the_buffer() {
        let src = "void f(f32 *a) {\n    u8 sp[256];\n    s16 sp108;\n    M2C_UNK sp80;\n    s32 temp_t;\n\n    do {\n        temp_t = sp108 * 4;\n        M2C_FIELD((sp + temp_t), f32 *, 0x80) = M2C_FIELD((sp + temp_t), f32 *, 4);\n        *(sp + temp_t) = M2C_FIELD(&sp80, f32 *, 8);\n        sp108 += 1;\n    } while (sp108 < 3);\n}\n";
        let got = run(src, "sw $s0, 0x110($sp)\n");
        assert!(got.contains("f32 sp80[34];") && got.contains("f32 sp0[32];"), "{got}");
        assert!(got.contains("sp80[sp108] = sp0[sp108 + 1];") && got.contains("sp0[sp108] = sp80[2];"), "{got}");
        assert!(!got.contains("temp_t ="), "{got}");
    }

    #[test]
    fn an_array_a_callee_fills() {
        let src = "void f(s32 n) {\n    u8 sp[256];\n    s32 sp32;\n    u16 sp30;\n\n    fill(&sp30);\n    g(sp30, M2C_FIELD((sp + (n * 2)), u16 *, 0x2E), sp32);\n}\n";
        let got = run(src, "/* 0 */  sw         $s0, 0x50($sp)\n");
        assert!(got.contains("u16 sp30[16];") && got.contains("fill(sp30);"), "{got}");
        assert!(got.contains("g(sp30[0], sp30[n - 1], sp30[1]);") && !got.contains("sp32") && !got.contains("sp[256]"), "{got}");
    }

    #[test]
    fn leaves_an_unknown_use_of_the_buffer() {
        let src = "void f(s32 n) {\n    u8 sp[256];\n\n    g(M2C_FIELD((sp + (n * 2)), u16 *, 4), sp + 1);\n}\n";
        assert_eq!(run(src, "sw $s0, 0x50($sp)\n"), "");
    }
}
