//! Rust-only repair: fold an m2c field increment + scaled `M2C_FIELD` array lookup on the same base
//! pointer into a local typed-struct view with a preincremented index field:
//!
//! ```c
//! temp_v0 = M2C_FIELD(arg0, s16 *, 0x1C4A) + 1;
//! M2C_FIELD(arg0, s16 *, 0x1C4A) = temp_v0;
//! if (arg1 != M2C_FIELD((arg0 + (temp_v0 * 2)), s16 *, 0x1C34)) {
//! ```
//! ->
//! ```c
//! typedef struct {
//!     u8 _pad0[0x1C34];
//!     s16 arr[11];
//!     s16 idx;
//! } __repair_idx_arr_0;
//! ...
//! if (arg1 != ((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx]) {
//! ```
//!
//! Hypothesis (observed on `aero-fighters-assaul` `func_8030F364`, 52 insns,
//! `ido-5.3 -O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`; IDO's source is not public):
//! writing the increment as a separate `M2C_FIELD` store before the lookup (or even as a separate
//! struct-field store `temp_v0 = arg0->idx + 1; arg0->idx = temp_v0; if (arg1 != arg0->arr[temp_v0])`)
//! schedules `sh $t9, 0x1c4a($a0)` before `addu $t1, $a0, $t0` (score 60), and a raw `M2C_FIELD`
//! preincrement without a struct view regresses to score 1160. Folding both into a typed struct view
//! with `->arr[++...->idx]` places `sh` between `addu` and `lh` and matches byte-identically
//! (score 60 -> 0 from `best.c`).
//!
//! Whole-function view (`whole_function_view`): m2c's expanded form of those accesses
//! (`*((s32 *) (((s8 *) arg0) + 0x54C))`), a decrement followed by an increment written as three temporaries
//! (`t2 = F - 1; t3 = t2 + 1; F = t2; F = t3;`, or `t3 = (F - 1) + 1; F = F - 1; F = t3;`) and a restore of the index
//! (`F = t - 1;`) are read as the same access, so a function with several such lookups is rewritten together on one
//! typed struct: the pointer parameter takes the struct type, each lookup is `arg0->arr[++arg0->idx]` and each restore
//! `arg0->idx--`. Seen on a 43-instruction `ido-7.1 -O2 -mips2` function with three lookups on one pointer: with raw
//! offset casts IDO keeps the incremented index live across blocks instead of reloading it, and the typed form made it
//! byte-identical (660 -> 0). The score of this path is from that one function (not re-judged here: its project was
//! not available when the path was written; the text it produces is the request's `after` C).
use super::csource::find;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;
const FAMILY: &str = "struct_preinc_subscript";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 91,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn type_size(ty: &str) -> Option<i128> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        _ => None,
    }
}

fn st(chars: &[char]) -> String {
    chars.iter().collect()
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(chars: &[char], word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    if w.is_empty() || chars.len() < w.len() {
        return false;
    }
    let mut i = 0;
    while i + w.len() <= chars.len() {
        if chars[i..i + w.len()] == w[..] {
            let before_ok = i == 0 || !is_word_char(chars[i - 1]);
            let after_ok = i + w.len() == chars.len() || !is_word_char(chars[i + w.len()]);
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Check that the gap between the store statement and the subscript expression stays within the
/// immediately following statement and contains no assignment or control-flow boundary.
fn safe_gap(gap: &[char]) -> bool {
    let mut i = 0;
    while i < gap.len() {
        match gap[i] {
            ';' | '{' | '}' => return false,
            '+' if gap.get(i + 1) == Some(&'+') => return false,
            '-' if gap.get(i + 1) == Some(&'-') => return false,
            '=' => {
                let prev = i.checked_sub(1).and_then(|j| gap.get(j).copied());
                let next = gap.get(i + 1).copied();
                let cmp = matches!(prev, Some('!' | '=' | '<' | '>')) || next == Some('=');
                if !cmp {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    true
}

fn build_struct_typedef(
    struct_name: &str,
    arr_off: i128,
    elem_ty: &str,
    elem_size: i128,
    idx_off: i128,
    idx_ty: &str,
    idx_size: i128,
) -> Option<String> {
    if arr_off < 0 || idx_off < 0 {
        return None;
    }
    if arr_off % elem_size != 0 || idx_off % idx_size != 0 {
        return None;
    }
    let mut fields = String::new();
    if arr_off < idx_off {
        let span_bytes = idx_off - arr_off;
        if span_bytes < elem_size {
            return None;
        }
        if arr_off > 0 {
            fields.push_str(&format!("    u8 _pad0[0x{arr_off:X}];\n"));
        }
        let count = span_bytes / elem_size;
        let rem = span_bytes % elem_size;
        fields.push_str(&format!("    {elem_ty} arr[{count}];\n"));
        if rem > 0 {
            fields.push_str(&format!("    u8 _pad1[0x{rem:X}];\n"));
        }
        fields.push_str(&format!("    {idx_ty} idx;\n"));
    } else if idx_off < arr_off {
        let gap_bytes = arr_off - (idx_off + idx_size);
        if gap_bytes < 0 {
            return None;
        }
        if idx_off > 0 {
            fields.push_str(&format!("    u8 _pad0[0x{idx_off:X}];\n"));
        }
        fields.push_str(&format!("    {idx_ty} idx;\n"));
        if gap_bytes > 0 {
            fields.push_str(&format!("    u8 _pad1[0x{gap_bytes:X}];\n"));
        }
        fields.push_str(&format!("    {elem_ty} arr[1];\n"));
    } else {
        return None;
    }
    Some(format!("typedef struct {{\n{fields}}} {struct_name};\n"))
}

fn fresh_struct_name(source: &[char]) -> String {
    for i in 0..100 {
        let name = format!("__repair_idx_arr_{i}");
        if !has_word(source, &name) {
            return name;
        }
    }
    "__repair_idx_arr_99".to_string()
}


// ---- the whole-function view ------------------------------------------------------------------------------------

/// `f(text)` for each match of `pattern`, the matched text replaced by what it returns (`None`: left as it was).
fn replace_matches(pattern: &crate::pyre::Regex, t: &[char], f: impl Fn(&[char], &[Option<usize>]) -> Option<String>) -> Text {
    let mut out: Text = vec![];
    let mut at = 0;
    for hit in pattern.find_all(t) {
        let (s, e) = span(&hit, 0);
        if s < at {
            continue;
        }
        if let Some(r) = f(t, &hit) {
            out.extend_from_slice(&t[at..s]);
            out.extend(r.chars());
            at = e;
        }
    }
    out.extend_from_slice(&t[at..]);
    out
}

/// m2c's expanded field access as `M2C_FIELD`: `*((T *) (((s8 *) base) + off))` and, for an element,
/// `*((T *) (((s8 *) (base + (idx * k))) + off))`.
fn collapse_expanded_derefs(t: &[char]) -> Text {
    let ty = r"(?:s8|u8|s16|u16|s32|u32|f32)";
    let head = r"\*\s*\(\s*\(\s*(?P<ty>TY)\s*\*\s*\)\s*\(\s*\(\s*\(\s*s8\s*\*\s*\)\s*".replace("TY", ty);
    let tail = format!(r"\s*\)\s*\+\s*(?P<off>{NUMBER})\s*\)\s*\)");
    let plain = re_m(&format!(r"{head}(?P<base>{IDENT}){tail}"));
    let sum = re_m(&format!(r"{head}(?P<sum>\(\s*{IDENT}\s*\+\s*(?:\(\s*{IDENT}\s*(?:\*|<<)\s*{NUMBER}\s*\)|{IDENT})\s*\)){tail}"));
    let one = |pat: &crate::pyre::Regex, key: &'static str, t: &[char]| {
        let key = pat.names[key];
        replace_matches(pat, t, |t, h| {
            Some(format!("M2C_FIELD({}, {} *, {})", st(group(t, h, key)), st(group(t, h, pat.names["ty"])), st(group(t, h, pat.names["off"]))))
        })
    };
    let t = one(&sum, "sum", t);
    unwrap_field_parens(&one(&plain, "base", &t))
}

/// `(M2C_FIELD(...))` as `M2C_FIELD(...)`: m2c parenthesises each access, and the repair's patterns read a bare one. The
/// parentheses of a call (`g(M2C_FIELD(...))`) stay.
fn unwrap_field_parens(t: &[char]) -> Text {
    let mut t = t.to_vec();
    let mut from = 0;
    while let Some(at) = (from..t.len()).find(|&i| t[i..].starts_with(&cs("M2C_FIELD(")) && (i == 0 || !is_word_char(t[i - 1]))) {
        from = at + 1;
        let open = at + "M2C_FIELD".len();
        let mut depth = 0usize;
        let Some(close) = (open..t.len()).find(|&i| {
            match t[i] {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth == 0
        }) else { break };
        let before = (0..at).rev().find(|&i| !t[i].is_whitespace());
        let after = (close + 1..t.len()).find(|&i| !t[i].is_whitespace());
        let (Some(b), Some(a)) = (before, after) else { continue };
        if t[b] != '(' || t[a] != ')' {
            continue;
        }
        let callee = (0..b).rev().find(|&i| !t[i].is_whitespace());
        if callee.is_some_and(|c| is_word_char(t[c]) || matches!(t[c], ')' | ']')) {
            continue;
        }
        t.remove(a);
        t.remove(b);
        from = 0;
    }
    t
}

/// The scaffolding and spellings m2c puts around those accesses, without changing what the code does:
/// `do { S } while (0);` and `if (0) { }`, `t = (x * k) & 0xFFFFFFFFFFFFFFFFu;` used once as `(base + t)`, and a decrement
/// followed by an increment of one field written through temporaries, as `F = F - 1; t3 = F + 1; F = t3;`.
fn normalize_index_chains(t: &[char]) -> Text {
    let field = format!(r"M2C_FIELD\s*\(\s*{IDENT}\s*,\s*(?:s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*{NUMBER}\s*\)");
    let mut t = replace_matches(&re_m(r"\bdo\s*\{\s*(?P<s>[^;{}]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;"), t, |t, h| Some(st(group(t, h, 1)).to_string()));
    t = replace_matches(&re_m(r"[ \t]*\bif\s*\(\s*0\s*\)\s*\{\s*\}[ \t]*\n?"), &t, |_, _| Some(String::new()));
    // `t = (x * k) & 0xFFFFFFFFFFFFFFFFu;` read once as `base + t`
    let masked = re_m(&format!(r"(?P<lead>^[ \t]*)(?P<t>{IDENT})\s*=\s*(?P<e>\(\s*{IDENT}\s*(?:\*|<<)\s*{NUMBER}\s*\))\s*&\s*0[xX][fF]{{16}}[uUlL]*\s*;[ \t]*\n?"));
    for hit in masked.find_all(&t.clone()) {
        let name = st(group(&t, &hit, masked.names["t"]));
        let expr = st(group(&t, &hit, masked.names["e"]));
        let (s, e) = span(&hit, 0);
        let rest: Text = t[..s].iter().chain(t[e..].iter()).copied().collect();
        // its declaration is not a use
        let declared = re_m(&format!(r"^[ \t]*(?:int|s8|u8|s16|u16|s32|u32)\s+{name}\s*;[ \t]*\n?"));
        let rest = replace_matches(&declared, &rest, |_, _| Some(String::new()));
        let uses = re_m(&format!(r"\b{name}\b")).find_all(&rest);
        let one = re_m(&format!(r"\+\s*{name}\s*\)")).find_all(&rest);
        if uses.len() == 1 && one.len() == 1 {
            let (us, ue) = span(&one[0], 0);
            let mut out: Text = rest[..us].to_vec();
            out.extend(format!("+ {expr})").chars());
            out.extend_from_slice(&rest[ue..]);
            t = out;
            break;
        }
    }
    // a decrement then an increment through temporaries
    let chain1 = re_m(&format!(
        r"(?P<lead>^[ \t]*)(?P<t2>{IDENT})\s*=\s*(?P<f>{field})\s*-\s*1\s*;\s*(?P<t3>{IDENT})\s*=\s*(?P=t2)\s*\+\s*1\s*;\s*(?P=f)\s*=\s*(?P=t2)\s*;\s*(?P=f)\s*=\s*(?P=t3)\s*;"
    ));
    t = replace_matches(&chain1, &t, |t, h| {
        let g = |k: &str| st(group(t, h, chain1.names[k]));
        let (lead, f, t3) = (g("lead"), g("f"), g("t3"));
        Some(format!("{lead}{f} = {f} - 1;\n{lead}{t3} = {f} + 1;\n{lead}{f} = {t3};"))
    });
    let chain2 = re_m(&format!(
        r"(?P<lead>^[ \t]*)(?P<t3>{IDENT})\s*=\s*\(\s*(?P<f>{field})\s*-\s*1\s*\)\s*\+\s*1\s*;\s*(?P=f)\s*=\s*(?P=f)\s*-\s*1\s*;\s*(?P=f)\s*=\s*(?P=t3)\s*;"
    ));
    replace_matches(&chain2, &t, |t, h| {
        let g = |k: &str| st(group(t, h, chain2.names[k]));
        let (lead, f, t3) = (g("lead"), g("f"), g("t3"));
        Some(format!("{lead}{f} = {f} - 1;\n{lead}{t3} = {f} + 1;\n{lead}{f} = {t3};"))
    })
}

/// The first lookup after `rest`'s start that indexes `base` with `temp`: `(start, end, elem_ty, elem_size, arr_off)`.
fn subscript_of(rest: &[char], base: &str, temp: &str) -> Option<(usize, usize, String, i128, i128)> {
    let by_base = re_m(&format!(
        r"\bM2C_FIELD\s*\(\s*\(?\s*(?P<base>{IDENT})\s*\+\s*(?:\(?\s*(?P<idx>{IDENT})\s*(?P<op>\*|<<)\s*(?P<factor>{NUMBER})\s*\)?|(?P<idx1>{IDENT}))\s*\)?\s*,\s*(?P<ty>s8|u8|s16|u16|s32|u32|f32)\s*\*\s*,\s*(?P<off>{NUMBER})\s*\)"
    ));
    for hit in by_base.find_all(rest) {
        let get = |k: &str| st(group(rest, &hit, by_base.names[k]));
        let idx = if get("idx").is_empty() { get("idx1") } else { get("idx") };
        if get("base") != base || idx != temp {
            continue;
        }
        let ty = get("ty");
        let (Some(size), Some(off)) = (type_size(&ty), integer(group(rest, &hit, by_base.names["off"]))) else { continue };
        let stride = match get("op").as_str() {
            "" => Some(1i128),
            "*" => integer(group(rest, &hit, by_base.names["factor"])),
            "<<" => integer(group(rest, &hit, by_base.names["factor"])).and_then(|s| u32::try_from(s).ok()).filter(|s| *s < 10).map(|s| 1i128 << s),
            _ => None,
        };
        if stride == Some(size) {
            let (s, e) = span(&hit, 0);
            return Some((s, e, ty, size, off));
        }
    }
    None
}

/// The index restore after a lookup, `F = temp - 1;` (m2c's casts around it allowed), as `(start, end)` in `rest`:
/// only when it is the first statement of the block the lookup's `if` opens, so the field still holds `temp`.
fn restore_after(rest: &[char], temp: &str, field: &str) -> Option<(usize, usize)> {
    let restore = re_m(&format!(
        r"\{{\s*(?P<s>{field}\s*=\s*(?:\(\s*(?:s8|u8|s16|u16|s32|u32)\s*\)\s*)?\(?\s*{temp}\s*-\s*1\s*\)?\s*;)"
    ));
    let hit = restore.find_all(rest).into_iter().next()?;
    let (s, e) = span(&hit, 1);
    let before = &rest[..s];
    // nothing but the lookup's condition lies between the lookup and that block's brace
    let brace = before.iter().rposition(|&c| c == '{')?;
    if before[..brace].iter().any(|&c| matches!(c, ';' | '{' | '}')) {
        return None;
    }
    Some((s, e))
}

/// A function that looks up an array through a field that it first increments, several times on one pointer, as one typed
/// struct (see the module's note). `None` when it has no such lookup, the lookups disagree about the layout, or the
/// index temporaries are read in any other way.
pub fn whole_function_view(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (fn_start, _) = find(source, name)?;
    let line = source[..fn_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let region: Text = collapse_expanded_derefs(&source[line..part.end]);
    let region = normalize_index_chains(&region);
    if region == source[line..part.end] {
        return None;
    }
    let r = &region[..];

    let inc = re_m(&format!(
        concat!(
            r"(?P<indent>^[ \t]*)(?P<temp>{i})\s*=\s*M2C_FIELD\s*\(\s*(?P<base>{i})\s*,\s*(?P<ty>s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*(?P<off>{n})\s*\)\s*\+\s*1\s*;\s*",
            r"M2C_FIELD\s*\(\s*(?P=base)\s*,\s*(?P=ty)\s*\*\s*,\s*(?P=off)\s*\)\s*=\s*(?P=temp)\s*;[ \t]*\n?"
        ),
        i = IDENT,
        n = NUMBER
    ));
    let hits = inc.find_all(r);
    if hits.is_empty() {
        return None;
    }
    let get = |h: &[Option<usize>], k: &str| st(group(r, h, inc.names[k]));
    let (base, ity, ioff) = (get(&hits[0], "base"), get(&hits[0], "ty"), get(&hits[0], "off"));
    let (isize_, ioff_n) = (type_size(&ity)?, integer(&cs(&ioff))?);
    let field = format!(r"M2C_FIELD\s*\(\s*{base}\s*,\s*{ity}\s*\*\s*,\s*{ioff}\s*\)");
    let struct_name = fresh_struct_name(source);
    let view_of = format!("(({struct_name} *){base})->");

    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut layout: Option<(String, i128, i128)> = None;
    let mut temps: Vec<String> = vec![];
    for (n, h) in hits.iter().enumerate() {
        if get(h, "base") != base || get(h, "ty") != ity || get(h, "off") != ioff {
            return None;
        }
        let temp = get(h, "temp");
        let (is, ie) = span(h, 0);
        let limit = hits.get(n + 1).map_or(r.len(), |next| span(next, 0).0);
        let rest = &r[ie..limit];
        let (ss, se, ety, esize, aoff) = subscript_of(rest, &base, &temp)?;
        if !safe_gap(&rest[..ss]) {
            return None;
        }
        match &layout {
            None => layout = Some((ety.clone(), esize, aoff)),
            Some((t0, _, a0)) if *t0 != ety || *a0 != aoff => return None,
            _ => {}
        }
        edits.push((is, ie, get(h, "indent").chars().collect()));
        edits.push((ie + ss, ie + se, cs(&format!("{view_of}arr[++{view_of}idx]"))));
        let mut used = re_m(&format!(r"\b{temp}\b")).find_all(&rest[se..]).len();
        if let Some((rs, re_)) = restore_after(&rest[se..], &temp, &field) {
            edits.push((ie + se + rs, ie + se + re_, cs(&format!("{view_of}idx--;"))));
            used -= 1;
        }
        if used != 0 {
            return None;
        }
        temps.push(temp);
    }
    let (ety, esize, aoff) = layout?;
    let typedef = build_struct_typedef(&struct_name, aoff, &ety, esize, ioff_n, &ity, isize_)?;

    let mut text = edit(r, &edits);
    // `F = F - 1;` left by a decrement chain, then every other access to the index field
    let dec = re_m(&format!(r"{field}\s*=\s*{field}\s*-\s*1\s*;"));
    text = replace_matches(&dec, &text, |_, _| Some(format!("{view_of}idx--;")));
    text = replace_matches(&re_m(&field), &text, |_, _| Some(format!("{view_of}idx")));
    if has_word(&text, "M2C_FIELD") {
        return None;
    }
    // the index temporaries are gone: their declarations go with them
    let mut gone: Vec<String> = temps;
    for name in re_m(&format!(r"^[ \t]*(?:int|s8|u8|s16|u16|s32|u32)\s+(?P<n>{IDENT})\s*;")).find_all(&text.clone()).iter().map(|h| st(group(&text.clone(), h, 1))) {
        gone.push(name);
    }
    for name in gone {
        let uses = re_m(&format!(r"\b{name}\b")).find_all(&text).len();
        if uses == 1 {
            text = replace_matches(&re_m(&format!(r"^[ \t]*(?:int|s8|u8|s16|u16|s32|u32)\s+{name}\s*;[ \t]*\n?")), &text, |_, _| Some(String::new()));
        }
    }
    // the pointer parameter takes the struct type when every use of it is one of these accesses
    let cast = format!("(({struct_name} *){base})->");
    let stripped = st(&text).replace(&cast, "\u{1}");
    let param = re_m(&format!(r"(?P<ty>\b(?:u8|s8|void)\s*\*\s*){base}\b(?=\s*[,)])"));
    let plain_uses = re_m(&format!(r"\b{base}\b")).find_all(&cs(&stripped)).len();
    let shape = param.find_all(&cs(&stripped)).len();
    let text = if shape == 1 && plain_uses == 1 {
        let t = stripped.replace('\u{1}', &format!("{base}->"));
        let t = replace_matches(&param, &cs(&t), |_, _| Some(format!("{struct_name} *{base}")));
        t
    } else {
        text
    };
    let mut out: Text = source[..line].to_vec();
    out.extend(cs(&typedef));
    out.extend(if region.is_empty() { vec![] } else { text });
    out.extend_from_slice(&source[part.end..]);
    (out != source).then_some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let at = part.opening + 1;

    // Match:
    //   temp = M2C_FIELD(base, idx_ty *, idx_off) + 1;
    //   M2C_FIELD(base, idx_ty *, idx_off) = temp;
    let inc_pat = re_m(&format!(
        concat!(
            r"(?P<indent>[ \t]*)",
            r"(?P<temp>{i})\s*=\s*M2C_FIELD\s*\(\s*(?P<base>{i})\s*,\s*(?P<idx_ty>s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*(?P<idx_off>{n})\s*\)\s*\+\s*1\s*;\s*",
            r"M2C_FIELD\s*\(\s*(?P<base2>{i})\s*,\s*(?P<idx_ty2>s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*(?P<idx_off2>{n})\s*\)\s*=\s*(?P<temp2>{i})\s*;\s*"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    // Match either:
    //   M2C_FIELD((base + (temp * scale)), elem_ty *, arr_off)
    //   M2C_FIELD(base + temp * scale, elem_ty *, arr_off)
    //   M2C_FIELD((base + temp), elem_ty *, arr_off)             (when sizeof(elem_ty) == 1)
    let sub_base_pat = re_m(&format!(
        concat!(
            r"\bM2C_FIELD\s*\(\s*\(?\s*(?P<base>{i})\s*\+\s*",
            r"(?:\(?\s*(?P<idx>{i})\s*(?P<op>\*|<<)\s*(?P<factor>{n})\s*\)?|(?P<idx1>{i}))\s*\)?\s*,\s*",
            r"(?P<elem_ty>s8|u8|s16|u16|s32|u32|f32)\s*\*\s*,\s*",
            r"(?P<arr_off>{n})\s*\)"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    // Also match:
    //   M2C_FIELD(base, elem_ty *, (temp * scale) + arr_off)
    //   M2C_FIELD(base, elem_ty *, arr_off + (temp * scale))
    let sub_off_pat = re_m(&format!(
        concat!(
            r"\bM2C_FIELD\s*\(\s*(?P<base>{i})\s*,\s*",
            r"(?P<elem_ty>s8|u8|s16|u16|s32|u32|f32)\s*\*\s*,\s*",
            r"\(?\s*(?P<idx>{i})\s*(?P<op>\*|<<)\s*(?P<factor>{n})\s*\)?\s*\+\s*(?P<arr_off>{n})\s*\)"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    let Some((fn_start, _)) = find(source, name) else {
        return vec![];
    };
    let insert_at = source[..fn_start]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let struct_name = fresh_struct_name(source);

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();
    let fam = cs(FAMILY);
    if let Some(whole) = whole_function_view(source, name) {
        seen.insert(whole.clone());
        out.push((fam.clone(), whole));
    }

    for hit in inc_pat.find_all(body) {
        let get = |k| st(group(body, &hit, inc_pat.names[k]));
        let temp = get("temp");
        let base = get("base");
        let idx_ty = get("idx_ty");
        let idx_off_s = get("idx_off");

        if temp != get("temp2")
            || base != get("base2")
            || idx_ty != get("idx_ty2")
            || idx_off_s != get("idx_off2")
        {
            continue;
        }
        let Some(idx_size) = type_size(&idx_ty) else {
            continue;
        };
        let Some(idx_off) = integer(group(body, &hit, inc_pat.names["idx_off"])) else {
            continue;
        };
        let (inc_s, inc_e) = span(&hit, 0);
        if body[inc_s..inc_e] != source[at + inc_s..at + inc_e] {
            continue;
        }

        // Search for the first matching M2C_FIELD subscript after inc_e.
        let rest = &body[inc_e..];
        let mut matched: Option<(usize, usize, String, i128, i128)> = None;

        if let Some(sh) = sub_base_pat.search(rest, 0) {
            let sget = |k| st(group(rest, &sh, sub_base_pat.names[k]));
            let s_base = sget("base");
            let s_idx = if !sget("idx").is_empty() {
                sget("idx")
            } else {
                sget("idx1")
            };
            let elem_ty = sget("elem_ty");
            if s_base == base && s_idx == temp {
                if let (Some(elem_size), Some(arr_off)) = (
                    type_size(&elem_ty),
                    integer(group(rest, &sh, sub_base_pat.names["arr_off"])),
                ) {
                    let op = sget("op");
                    let stride = if op.is_empty() {
                        Some(1i128)
                    } else if let Some(factor) =
                        integer(group(rest, &sh, sub_base_pat.names["factor"]))
                    {
                        match op.as_str() {
                            "*" => Some(factor),
                            "<<" => u32::try_from(factor)
                                .ok()
                                .and_then(|s| (s < 10).then(|| 1i128 << s)),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if stride == Some(elem_size) {
                        let (ss, se) = span(&sh, 0);
                        matched = Some((inc_e + ss, inc_e + se, elem_ty, elem_size, arr_off));
                    }
                }
            }
        }

        if matched.is_none() {
            if let Some(sh) = sub_off_pat.search(rest, 0) {
                let sget = |k| st(group(rest, &sh, sub_off_pat.names[k]));
                let s_base = sget("base");
                let s_idx = sget("idx");
                let elem_ty = sget("elem_ty");
                if s_base == base && s_idx == temp {
                    if let (Some(elem_size), Some(arr_off)) = (
                        type_size(&elem_ty),
                        integer(group(rest, &sh, sub_off_pat.names["arr_off"])),
                    ) {
                        if let Some(factor) =
                            integer(group(rest, &sh, sub_off_pat.names["factor"]))
                        {
                            let stride = match sget("op").as_str() {
                                "*" => Some(factor),
                                "<<" => u32::try_from(factor)
                                    .ok()
                                    .and_then(|s| (s < 10).then(|| 1i128 << s)),
                                _ => None,
                            };
                            if stride == Some(elem_size) {
                                let (ss, se) = span(&sh, 0);
                                matched =
                                    Some((inc_e + ss, inc_e + se, elem_ty, elem_size, arr_off));
                            }
                        }
                    }
                }
            }
        }

        let Some((sub_s, sub_e, elem_ty, elem_size, arr_off)) = matched else {
            continue;
        };
        if body[sub_s..sub_e] != source[at + sub_s..at + sub_e] {
            continue;
        }
        if !safe_gap(&body[inc_e..sub_s]) {
            continue;
        }
        // Ensure `temp` is not referenced anywhere after the subscript expression.
        if has_word(&body[sub_e..], &temp) {
            continue;
        }
        let Some(typedef) = build_struct_typedef(
            &struct_name,
            arr_off,
            &elem_ty,
            elem_size,
            idx_off,
            &idx_ty,
            idx_size,
        ) else {
            continue;
        };

        let indent = get("indent");
        let sub_repl = format!("(({struct_name} *){base})->arr[++(({struct_name} *){base})->idx]");
        let cand = edit(
            source,
            &[
                (insert_at, insert_at, cs(&typedef)),
                (at + inc_s, at + inc_e, cs(&indent)),
                (at + sub_s, at + sub_e, cs(&sub_repl)),
            ],
        );
        if cand != source && seen.insert(cand.clone()) {
            out.push((fam.clone(), cand));
            if out.len() >= LIMIT {
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "struct_preinc_subscript.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| st(&t))
            .collect()
    }

    #[test]
    fn rewrites_m2c_field_preinc_subscript_into_struct_view() {
        let src = "\
extern s8 D_8032AA90;

void func_8030F364(u8 *arg0, s16 arg1) {
    s16 temp_v0;

    temp_v0 = M2C_FIELD(arg0, s16 *, 0x1C4A) + 1;
    M2C_FIELD(arg0, s16 *, 0x1C4A) = temp_v0;
    if (arg1 != M2C_FIELD((arg0 + (temp_v0 * 2)), s16 *, 0x1C34)) {
        M2C_FIELD(arg0, s16 *, 0x1C4A) = 0;
    }
    D_8032AA90 = 1;
}
";
        let out = run(src, "func_8030F364");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("typedef struct {\n    u8 _pad0[0x1C34];\n    s16 arr[11];\n    s16 idx;\n} __repair_idx_arr_0;\n"),
            "{}",
            out[0]
        );
        assert!(
            out[0].contains("if (arg1 != ((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx])"),
            "{}",
            out[0]
        );
        assert!(!out[0].contains("temp_v0 = M2C_FIELD"));
    }

    #[test]
    fn handles_offset_sum_form_and_idx_before_array() {
        let src = "\
void f(u8 *arg0, s16 arg1) {
    s16 t;
    t = M2C_FIELD(arg0, s16 *, 0x10) + 1;
    M2C_FIELD(arg0, s16 *, 0x10) = t;
    if (arg1 != M2C_FIELD(arg0, s16 *, (t * 2) + 0x20)) {
        M2C_FIELD(arg0, s16 *, 0x10) = 0;
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("    u8 _pad0[0x10];\n    s16 idx;\n    u8 _pad1[0xE];\n    s16 arr[1];\n"),
            "{}",
            out[0]
        );
        assert!(
            out[0].contains("if (arg1 != ((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx])"),
            "{}",
            out[0]
        );
    }

    #[test]
    fn a_byte_subscript_without_a_scale_does_not_panic() {
        // An error report: `(base + idx)` takes the pattern's `idx1` branch, so `idx` didn't take part and reading it
        // panicked (struct_preinc_subscript.rs:260).
        let src = "\
void f(u8 *arg0, s8 arg1) {
    s8 t;
    t = M2C_FIELD(arg0, s8 *, 0x10) + 1;
    M2C_FIELD(arg0, s8 *, 0x10) = t;
    if (arg1 != M2C_FIELD((arg0 + t), s8 *, 0x20)) {
        M2C_FIELD(arg0, s8 *, 0x10) = 0;
    }
}
";
        let _ = run(src, "f");
    }

    #[test]
    fn skips_when_temp_is_used_later() {
        let src = "\
s16 f(u8 *arg0, s16 arg1) {
    s16 t;
    t = M2C_FIELD(arg0, s16 *, 0x1C4A) + 1;
    M2C_FIELD(arg0, s16 *, 0x1C4A) = t;
    if (arg1 != M2C_FIELD((arg0 + (t * 2)), s16 *, 0x1C34)) {
        return t;
    }
    return 0;
}
";
        assert!(run(src, "f").is_empty());
    }


    #[test]
    fn rewrites_expanded_lookups_with_decrement_chains_on_one_typed_struct() {
        // m2c's expanded form: three lookups through a counter, the second and third after a decrement-then-increment
        let src = "\
s32 f(u8 *arg0, s32 arg1)
{
  int temp_t2;
  s32 temp_v0;
  s32 temp_v0_2;
  s32 temp_v0_3;
  s32 temp;
  temp_v0 = (*((s32 *) (((s8 *) arg0) + 0x30))) + 1;
  *((s32 *) (((s8 *) arg0) + 0x30)) = temp_v0;
  temp = (temp_v0 * 2) & 0xFFFFFFFFFFFFFFFFu;
  if ((*((s16 *) (((s8 *) (arg0 + temp)) + 0x10))) < arg1)
  {
    do
    {
      *((s32 *) (((s8 *) arg0) + 0x30)) = (s32) (temp_v0 - 1);
    }
    while (0);
    return 0;
  }
  temp_t2 = (*((s32 *) (((s8 *) arg0) + 0x30))) - 1;
  temp_v0_2 = temp_t2 + 1;
  *((s32 *) (((s8 *) arg0) + 0x30)) = temp_t2;
 if (0) { }
  *((s32 *) (((s8 *) arg0) + 0x30)) = temp_v0_2;
  if (arg1 < (*((s16 *) (((s8 *) (arg0 + (temp_v0_2 * 2))) + 0x10))))
  {
    *((s32 *) (((s8 *) arg0) + 0x30)) = (s32) (temp_v0_2 - 1);
    return 1;
  }
  temp_v0_3 = ((*((s32 *) (((s8 *) arg0) + 0x30))) - 1) + 1;
  *((s32 *) (((s8 *) arg0) + 0x30)) = (*((s32 *) (((s8 *) arg0) + 0x30))) - 1;
  *((s32 *) (((s8 *) arg0) + 0x30)) = temp_v0_3;
  if (arg1 == (*((s16 *) (((s8 *) (arg0 + (temp_v0_3 * 2))) + 0x10))))
  {
    return 1;
  }
  return 0;
}
";
        let out = run(src, "f");
        assert!(!out.is_empty());
        let got = &out[0];
        let want = "\
typedef struct {
    u8 _pad0[0x10];
    s16 arr[16];
    s32 idx;
} __repair_idx_arr_0;
s32 f(__repair_idx_arr_0 *arg0, s32 arg1)
{
  if (arg0->arr[++arg0->idx] < arg1)
  {
    arg0->idx--;
    return 0;
  }
  arg0->idx--;
  if (arg1 < arg0->arr[++arg0->idx])
  {
    arg0->idx--;
    return 1;
  }
  arg0->idx--;
  if (arg1 == arg0->arr[++arg0->idx])
  {
    return 1;
  }
  return 0;
}
";
        assert_eq!(got.split_whitespace().collect::<Vec<_>>(), want.split_whitespace().collect::<Vec<_>>(), "{got}");
    }

    #[test]
    fn expanded_lookups_with_another_use_of_the_pointer_keep_the_casts() {
        let src = "\
s32 f(u8 *arg0, s32 arg1)
{
  s32 t;
  t = (*((s32 *) (((s8 *) arg0) + 0x30))) + 1;
  *((s32 *) (((s8 *) arg0) + 0x30)) = t;
  if ((*((s16 *) (((s8 *) (arg0 + (t * 2))) + 0x10))) < arg1)
  {
    *((s32 *) (((s8 *) arg0) + 0x30)) = (s32) (t - 1);
    return g(arg0);
  }
  return 0;
}
";
        let out = run(src, "f");
        assert!(out[0].contains("s32 f(u8 *arg0, s32 arg1)"), "{}", out[0]);
        assert!(out[0].contains("((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx]"), "{}", out[0]);
        assert!(out[0].contains("((__repair_idx_arr_0 *)arg0)->idx--;"), "{}", out[0]);
    }

    #[test]
    fn a_temp_read_elsewhere_gives_no_whole_function_view() {
        let src = "\
s32 f(u8 *arg0, s32 arg1)
{
  s32 t;
  t = (*((s32 *) (((s8 *) arg0) + 0x30))) + 1;
  *((s32 *) (((s8 *) arg0) + 0x30)) = t;
  if ((*((s16 *) (((s8 *) (arg0 + (t * 2))) + 0x10))) < arg1)
  {
    return t;
  }
  return 0;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn dispatch_answers() {
        let src = "void f(u8 *arg0, s16 arg1) { s16 t; t = M2C_FIELD(arg0, s16 *, 0x20) + 1; M2C_FIELD(arg0, s16 *, 0x20) = t; if (arg1 != M2C_FIELD((arg0 + (t * 2)), s16 *, 0x10)) {} }";
        let a = [src, "f"];
        assert!(dispatch("struct_preinc_subscript.variants", &a).is_some());
        assert!(dispatch("other", &a).is_none());
    }
}
