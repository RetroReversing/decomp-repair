//! short_leaf_drafts.py: recover short KMC function forms whose complete target instructions prove the repair.
//! Public: `applies(asm)` and `variants(source, name, asm, header)`. `None` (`ni`) only where the Python raises (a number beyond
//! `i128`, `abi_register_names` handing back, or the closing brace of the body not found).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{group, re, slice, span};
use super::{cs, escape, leaf_frame_repairs, varargs_signature_repairs};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn txt(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { txt(&escape(t)) }
fn has(t: &[char], n: &str) -> bool { t.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars())) }

fn full(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

#[derive(Clone, Copy, PartialEq)]
enum Key { SquareRoot, HalfwordStore, BitReturn, FramedReturn, VarargsSpill, IndexedStackHalfword }

fn patterns() -> Vec<(Key, String)> {
    let sym = format!(r"({IDENT})(?: \+ ({NUMBER}))?");
    vec![
        (Key::SquareRoot, r"jr \$ra\nsqrt\.s \$(?:f0|fv0), \$(?:f12|fa0)".to_string()),
        // value1 address2 symbol3 offset4
        (Key::HalfwordStore, format!(r"ori \$v0, \$zero, ({NUMBER})\nlui \$at, %hi\((?P<address>({IDENT})(?: \+ ({NUMBER}))?)\)\njr \$ra\nsh \$v0, %lo\((?P=address)\)\(\$at\)")),
        // address1 symbol2 offset3 mask4
        (Key::BitReturn, format!(r"lui \$v0, %hi\((?P<address>{sym})\)\nlw \$v0, %lo\((?P=address)\)\(\$v0\)\nandi \$v0, \$v0, ({NUMBER})\njr \$ra\nsltu \$v0, \$zero, \$v0")),
        // size1 value2
        (Key::FramedReturn, format!(r"addiu \$sp, \$sp, -(?P<size>{NUMBER})\naddiu \$v0, \$zero, (-?{NUMBER})\njr \$ra\naddiu \$sp, \$sp, (?P=size)")),
        (Key::VarargsSpill, r"sw \$a0, (?:0x0|0)?\(\$sp\)\nsw \$a1, (?:0x4|4)\(\$sp\)\nsw \$a2, (?:0x8|8)\(\$sp\)\n(?:jr \$ra\nsw \$a3, (?:0x[cC]|12)\(\$sp\)|sw \$a3, (?:0x[cC]|12)\(\$sp\)\njr \$ra\nnop)".to_string()),
        // base1 shift2
        (Key::IndexedStackHalfword, format!(r"lw \$v0, (?P<base>{NUMBER})\(\$a0\)\nandi \$a1, \$a1, (?:0x[fF]{{4}}|65535)\nsll \$a1, \$a1, (?P<shift>{NUMBER})\naddu \$v0, \$a1, \$v0\nsh \$a2, (?:0x0|0)?\(\$v0\)\nlw \$v0, (?P=base)\(\$a0\)\naddu \$v0, \$a1, \$v0\nsh \$a3, (?:0x2|2)\(\$v0\)\nlw \$v0, (?P=base)\(\$a0\)\nlhu \$v1, (?:0x12|18)\(\$sp\)\naddu \$a1, \$a1, \$v0\njr \$ra\nsh \$v1, (?:0x4|4)\(\$a1\)")),
    ]
}

/// `_target(asm)`: the matching pattern's key, its text and captures; the outer `None` is `ni`.
fn target(asm: &[char]) -> Option<Option<(Key, Text, Caps)>> {
    if asm.is_empty() || asm.len() > 1500 || asm.iter().filter(|c| **c == '\n').count() > 15 { return Some(None); }
    let mut text: Text = vec![];
    let mut first = true;
    for line in lines_of(asm)? {
        if line.starts_with(&cs("glabel ")) || line.starts_with(&cs("endlabel ")) { continue; }
        if !first { text.push('\n'); }
        first = false;
        text.extend(line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    for (key, p) in patterns() {
        if let Some(m) = full(&p, &text) { return Some(Some((key, text, m))); }
    }
    Some(None)
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(target(asm)?.is_some())
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((key, text, t)) = target(asm)? else { return Some(vec![]) };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let start = part.opening + 1;
    let end = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start)?;
    let body = slice(&part.clean, start, end).to_vec();
    let g = |k: usize| group(&text, &t, k);
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let n = esc(name);
    match key {
        Key::IndexedStackHalfword => {
            Some(match indexed_stack_halfword(&part, name, header, (g(1), g(2)), &body)? {
                Some(fixed) => vec![("indexed_stack_halfword".to_string(), fixed)],
                None => vec![],
            })
        }
        Key::VarargsSpill => Some(match varargs_signature_repairs::empty_home_leaf(source, name) {
            Some(f) if !f.is_empty() => vec![("varargs_signature".to_string(), f)],
            _ => vec![],
        }),
        Key::FramedReturn => {
            let Some(r) = full(&format!(r"\s*return\s+(-?{NUMBER})\s*;\s*"), &body) else { return Some(vec![]) };
            let (rv, tv) = (group(&body, &r, 1), g(2));
            if (rv.first() == Some(&'-')) != (tv.first() == Some(&'-'))
                || integer(rv.strip_prefix(&['-'][..]).unwrap_or(rv))? != integer(tv.strip_prefix(&['-'][..]).unwrap_or(tv))?
                || has(header, "__repair_frame")
            {
                return Some(vec![]);
            }
            let size = integer(g(1))?;
            if !(8 <= size && size <= 0x7ff8) || size % 8 != 0 { return Some(vec![]); }
            Some(leaf_frame_repairs::variants(source, name, asm)?.into_iter().filter(|(f, _)| f == "unused_frame_local").collect())
        }
        Key::SquareRoot => {
            let sig = re(&format!(r"\b(?:f32|float)\s+{n}\s*\(\s*(?:f32|float)\s+({IDENT})\s*\)\s*$"));
            let Some(signature) = sig.search(&part.clean[..part.opening], 0) else { return Some(vec![]) };
            if has(&both, "__builtin_sqrtf") { return Some(vec![]); }
            let arg = txt(group(&part.clean, &signature, 1));
            let Some(r) = full(&format!(r"\s*return\s+({n}|sqrtf)\({arg}\);\s*"), &body) else { return Some(vec![]) };
            let (a, b) = span(&r, 1);
            Some(vec![("measured_sqrt_leaf".to_string(), edit(source, &[(start + a, start + b, cs("__builtin_sqrtf"))]))])
        }
        Key::HalfwordStore | Key::BitReturn => {
            let (symbol, offset_g, offset_present) = if key == Key::HalfwordStore { (g(3), 4, t[8].is_some()) } else { (g(2), 3, t[6].is_some()) };
            let offset = if offset_present { integer(g(offset_g))? } else { 0 };
            let sy = txt(symbol);
            let mut pre = header.to_vec();
            pre.extend_from_slice(&source[..part.opening.min(source.len())]);
            if re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{sy}\b")).search(&pre, 0).is_some() { return Some(vec![]); }
            if key == Key::HalfwordStore {
                let value = integer(g(1))?;
                let Some(r) = full(&format!(r"\s*M2C_FIELD\(&{sy}, (s16) \*, ({NUMBER})\) = ({NUMBER});\s*"), &body) else { return Some(vec![]) };
                if !(32768 <= value && value <= 65535) || integer(group(&body, &r, 3))? != value { return Some(vec![]); }
                if integer(group(&body, &r, 2))? != offset { return Some(vec![]); }
                let (a, b) = span(&r, 1);
                return Some(vec![("measured_unsigned_halfword_store".to_string(), edit(source, &[(start + a, start + b, cs("u16"))]))]);
            }
            let Some(r) = full(
                &format!(r"(\s*)return (\(M2C_FIELD\(&{sy}, (?:s32|u32) \*, ({NUMBER})\) & ({NUMBER})\) != 0);(\s*)"),
                &body,
            ) else { return Some(vec![]) };
            // space1 condition2 offset3 mask4 tail5
            if integer(group(&body, &r, 3))? != offset || integer(group(&body, &r, 4))? != integer(g(4))? { return Some(vec![]); }
            let space = group(&body, &r, 1);
            let pad: Text = match space.iter().rposition(|c| *c == '\n') { Some(p) => space[p + 1..].to_vec(), None => space.to_vec() };
            let mut rep: Text = space.to_vec();
            rep.extend(cs("if ("));
            rep.extend_from_slice(group(&body, &r, 2));
            rep.extend(cs(") return 1;\n"));
            rep.extend_from_slice(&pad);
            rep.extend(cs("return 0;"));
            rep.extend_from_slice(group(&body, &r, 5));
            Some(vec![("measured_mask_boolean_return".to_string(), edit(source, &[(start, end, rep)]))])
        }
    }
}

/// `_indexed_stack_halfword(...)`: an out-of-register argument is a word, loaded as its halfword at byte two. The inner `None` is
/// Python's `None`; the outer is `ni`.
fn indexed_stack_halfword(part: &super::integer_repair_support::View, name: &[char], header: &[char], target: (&[char], &[char]), body: &[char]) -> Option<Option<Text>> {
    let n = esc(name);
    if re(&format!(r"\b{n}\s*\(")).search(header, 0).is_some() { return Some(None); }
    let sig = re(&format!(
        r"\bvoid\s+{n}\(void \*({IDENT}), (s32) ({IDENT}), s16 ({IDENT}), s16 ({IDENT}), (u16) ({IDENT})\)\s*$"
    ));
    let clean = &part.clean;
    let Some(signature) = sig.search(&clean[..part.opening], 0) else { return Some(None) };
    // obj1 index_type2 index3 first4 second5 stack_type6 stack7
    let (obj, index, first, second, stack) = (
        txt(group(clean, &signature, 1)), txt(group(clean, &signature, 3)), txt(group(clean, &signature, 4)),
        txt(group(clean, &signature, 5)), txt(group(clean, &signature, 7)),
    );
    let field = format!(r"M2C_FIELD\({obj}, s32 \*, (?P<base>{NUMBER})\)");
    let pattern = format!(
        r"\s*s32 (?P<local>{IDENT});\s*(?P=local) = (?P<scale_expr>\({index} & (?P<mask>{NUMBER})\) \* (?P<stride>{NUMBER}));\s*\*(?P<cast>\(s16 \*\))?\((?P=local) \+ {field}\) = {first};\s*M2C_FIELD\(\(\s*(?P=local) \+ M2C_FIELD\({obj}, s32 \*, (?P=base)\)\), s16 \*, (?P<two>{NUMBER})\) = {second};\s*M2C_FIELD\(\(\s*(?P=local) \+ M2C_FIELD\({obj}, s32 \*, (?P=base)\)\), u16 \*, (?P<four>{NUMBER})\) = (?P<value>{stack});\s*"
    );
    let draft = full(&pattern, body);
    let shift = integer(target.1)?;
    let Some(d) = draft else { return Some(None) };
    // local1 scale_expr2 mask3 stride4 cast5 base6 two7 four8 value9
    let ok = (1..=8).contains(&shift)
        && integer(group(body, &d, 4))? == 1i128 << shift
        && integer(group(body, &d, 6))? == integer(target.0)?
        && integer(group(body, &d, 3))? == 65535
        && integer(group(body, &d, 7))? == 2
        && integer(group(body, &d, 8))? == 4;
    if !ok { return Some(None); }
    let start = part.opening + 1;
    let (ss, se) = span(&d, 2);
    let (vs, ve) = span(&d, 9);
    let (its, ite) = span(&signature, 2);
    let (sts, ste) = span(&signature, 6);
    let mut fixes = vec![
        (its, ite, cs("u16")),
        (sts, ste, cs("s32")),
        (start + ss, start + se, cs(&format!("{index} << {shift}"))),
        (start + vs, start + ve, cs(&format!("((u16 *)&{stack})[1]"))),
    ];
    if d[10].is_none() {
        let at = body[se..].windows(2).position(|w| w[0] == '*' && w[1] == '(')? + se;
        fixes.push((start + at + 1, start + at + 1, cs("(s16 *)")));
    }
    Some(Some(edit(&part.source, &fixes)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "short_leaf_drafts.applies" => applies(&text(a[0])).map(b),
        "short_leaf_drafts.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            variants(&text(a[0]), &text(a[1]), &text(a[2]), &header).map(|v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
