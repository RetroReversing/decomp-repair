//! triangle_arm_calls.py: a triangle's three vertex addresses built in the arms of a halfword-or-byte index test.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re_m, slice};
use super::wave3_m_util::{find_sub, strip};
use super::wave10_p_util::{fm as fm0, gn, pat};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;

const FAMILY: &str = "triangle_arm_calls";
const LIMIT: usize = 4;

fn fm(p: &str) -> Regex {
    fm0(p, DOTALL)
}

fn calls_regex() -> Regex {
    fm(r"\s*(?P<call>@ID@)\s*\((?P<plane>[^;]*?),\s*(?P<c1>@ID@)\s*,\s*M2C_FIELD\((?P<obj>@ID@),\s*s32\s*\*,\s*0x34\)\s*\+\s*\(\s*(?P<c2>@ID@)\s*\*\s*4\s*\)\s*,\s*M2C_FIELD\((?P=obj),\s*s32\s*\*,\s*0x34\)\s*\+\s*\(\s*(?P<c3>@ID@)\s*\*\s*0xC\s*\)\s*\)\s*;?\s*$")
}

#[derive(Clone, PartialEq)]
struct CallM {
    call: Text,
    plane: Text,
    names: (Text, Text, Text),
    obj: Text,
}

fn call_match(call_rx: &Regex, text: &[char]) -> Option<CallM> {
    let c = call_rx.match_at(text, 0)?;
    Some(CallM {
        call: gn(text, &c, call_rx, "call"),
        plane: gn(text, &c, call_rx, "plane"),
        names: (gn(text, &c, call_rx, "c1"), gn(text, &c, call_rx, "c2"), gn(text, &c, call_rx, "c3")),
        obj: gn(text, &c, call_rx, "obj"),
    })
}

struct Arm {
    triple: (Text, Text),
    obj: Text,
    names: (Text, Text, Text),
    call: Option<CallM>,
}

/// `_arm`: what one arm computes; None for any other statements.
fn arm(call_rx: &Regex, body: &[char], ctype: &str, width: usize, stride: usize) -> Option<Arm> {
    let tmp_rx = fm(&format!(r"(?P<name>@ID@)\s*=\s*(?P<tris>.+?)\s*\+\s*\(\s*(?P<idx>@ID@)\s*\*\s*{stride}\s*\)"));
    let piece_rx = fm(r"(?P<name>@ID@)\s*=\s*(?:\(\s*u16\s*\)\s*)?(?P<rhs>.+)");
    let r1 = fm(&format!(r"M2C_FIELD\((?P<obj>@ID@),\s*s32\s*\*,\s*0x34\)\s*\+\s*\(\s*M2C_FIELD\((?P<at>.+),\s*{ctype}\s*\*,\s*0\)\s*\*\s*0xC\s*\)"));
    let r2 = fm(&format!(r"M2C_FIELD\((?P<at>.+),\s*{ctype}\s*\*,\s*{width}\)\s*\*\s*3"));
    let r3 = fm(&format!(r"M2C_FIELD\((?P<at>.+),\s*{ctype}\s*\*,\s*{}\)", 2 * width));
    let inline_rx = fm(&format!(r"\(\s*(?P<tris>.+?)\s*\+\s*\(\s*(?P<idx>@ID@)\s*\*\s*{stride}\s*\)\s*\)"));

    let mut fields: Option<(Text, Text)> = None;
    let (mut n1, mut n2, mut n3): (Option<Text>, Option<Text>, Option<Text>) = (None, None, None);
    let (mut at2, mut at3): (Option<Text>, Option<Text>) = (None, None);
    let mut call: Option<CallM> = None;
    let mut tmp: Option<(Text, Text, Text)> = None;
    for raw in body.split(|&c| c == ';') {
        let text = strip(raw);
        if text.is_empty() {
            continue;
        }
        if let Some(c) = tmp_rx.match_at(text, 0) {
            let tris = gn(text, &c, &tmp_rx, "tris");
            if find_sub(&tris, &cs("M2C_FIELD"), 0).is_some() && tmp.is_none() {
                tmp = Some((gn(text, &c, &tmp_rx, "name"), tris, gn(text, &c, &tmp_rx, "idx")));
                continue;
            }
        }
        if let Some(p) = piece_rx.match_at(text, 0) {
            let name = gn(text, &p, &piece_rx, "name");
            let rhs = gn(text, &p, &piece_rx, "rhs");
            if let Some(c) = r1.match_at(&rhs, 0) {
                n1 = Some(name);
                fields = Some((gn(&rhs, &c, &r1, "obj"), strip(&gn(&rhs, &c, &r1, "at")).to_vec()));
                continue;
            }
            if let Some(c) = r2.match_at(&rhs, 0) {
                n2 = Some(name);
                at2 = Some(strip(&gn(&rhs, &c, &r2, "at")).to_vec());
                continue;
            }
            if let Some(c) = r3.match_at(&rhs, 0) {
                n3 = Some(name);
                at3 = Some(strip(&gn(&rhs, &c, &r3, "at")).to_vec());
                continue;
            }
        }
        let mut with_semi = text.to_vec();
        with_semi.push(';');
        let wrapped = call_match(call_rx, &with_semi).or_else(|| call_match(call_rx, text));
        if wrapped.is_some() && call.is_none() {
            call = wrapped;
            continue;
        }
        return None;
    }
    let (fields, n1, n2, n3) = (fields?, n1?, n2?, n3?);
    let (at2, at3) = (at2?, at3?);
    if !(fields.1 == at2 && at2 == at3) {
        return None;
    }
    let at = fields.1.clone();
    let triple = if let Some((tname, tris, idx)) = tmp {
        if at != tname {
            return None;
        }
        (strip(&tris).to_vec(), idx)
    } else {
        let c = inline_rx.match_at(&at, 0)?;
        (strip(&gn(&at, &c, &inline_rx, "tris")).to_vec(), gn(&at, &c, &inline_rx, "idx"))
    };
    Some(Arm { triple, obj: fields.0, names: (n1, n2, n3), call })
}

fn call_of(m: &Option<CallM>, names: &(Text, Text, Text), obj: &[char]) -> Option<(Text, Text)> {
    let m = m.as_ref()?;
    if &m.names != names || m.obj != obj {
        return None;
    }
    Some((m.call.clone(), strip(&m.plane).to_vec()))
}

struct Site {
    start: usize,
    end: usize,
    cond: Text,
    half: Arm,
    byte: Arm,
    callee: Text,
    plane: Text,
}

fn t(s: &str) -> Text {
    cs(s)
}

fn rewrite(source: &[char], group: &[&Site]) -> Text {
    let mut edits = vec![];
    for s in group {
        let ls = source[..s.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent: Text = source[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let ind: String = indent.iter().collect();
        let j = |x: &Text| x.iter().collect::<String>();
        let verts = format!("M2C_FIELD({}, f32 **, 0x34)", j(&s.half.obj));
        let args: Vec<String> = (0..3).map(|k| format!("(s32)({verts} + tri[{k}] * 3)")).collect();
        let call = format!("{}({}, {});", j(&s.callee), j(&s.plane), args.join(", "));
        let text = format!(
            "if ({}) {{\n{ind}    u16 *tri = (u16 *){} + {} * 3;\n{ind}    {call}\n{ind}}} else {{\n{ind}    u8 *tri = (u8 *){} + {} * 3;\n{ind}    {call}\n{ind}}}",
            j(&strip(&s.cond).to_vec()), j(&s.half.triple.0), j(&s.half.triple.1), j(&s.byte.triple.0), j(&s.byte.triple.1)
        );
        edits.push((s.start, s.end, t(&text)));
    }
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(body, 0).is_some() || body.windows(5).any(|w| w == ['_', '_', 't', 'r', 'i']) {
        return vec![];
    }
    let clean = &part.clean;
    let call_rx = calls_regex();
    let arms = rx(&[&cs(&pat(r"if\s*\((?P<cond>[^{};]*)\)\s*\{(?P<half>[^{}]*)\}\s*else\s*\{(?P<byte>[^{}]*)\}(?P<after>\s*[^;{}]*;)?"))], DOTALL);
    let g = |n: &str| arms.names[n];
    let mut sites: Vec<Site> = vec![];
    for hit in finditer(&arms, clean, part.opening, part.end) {
        let sp = |n: &str| slice(clean, hit[2 * g(n)].unwrap_or(0), hit[2 * g(n) + 1].unwrap_or(0));
        let Some(half) = arm(&call_rx, sp("half"), "u16", 2, 6) else { continue };
        let Some(byte) = arm(&call_rx, sp("byte"), "u8", 1, 3) else { continue };
        if half.triple.1 != byte.triple.1 || half.obj != byte.obj || half.names != byte.names {
            continue;
        }
        let (callee, plane, end);
        if half.call.is_some() || byte.call.is_some() {
            let a = call_of(&half.call, &half.names, &half.obj);
            let b = call_of(&byte.call, &byte.names, &byte.obj);
            let (Some(a), Some(b)) = (a, b) else { continue };
            if a != b {
                continue;
            }
            (callee, plane) = a;
            end = hit[2 * g("byte") + 1].unwrap() + 1;
        } else {
            let after = if hit[2 * g("after")].is_some() { sp("after") } else { &[][..] };
            let found = call_of(&call_match(&call_rx, after), &half.names, &half.obj);
            let Some(f) = found else { continue };
            (callee, plane) = f;
            end = hit[1].unwrap();
        }
        let cond = sp("cond").to_vec();
        sites.push(Site { start: hit[0].unwrap(), end, cond, half, byte, callee, plane });
    }
    if sites.is_empty() {
        return vec![];
    }
    let mut found = vec![];
    if sites.len() > 1 {
        found.push((FAMILY.to_string(), rewrite(source, &sites.iter().collect::<Vec<_>>())));
    }
    for s in sites.iter().take(LIMIT) {
        found.push((FAMILY.to_string(), rewrite(source, &[s])));
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "triangle_arm_calls.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}
