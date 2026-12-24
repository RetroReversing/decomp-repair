//! global_array_repairs.py: global tables and scalars as the source declared them (`variants(source, name)`). Complete.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::local_inline_repairs;
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;

type Fam = (&'static str, Text);
const D: &str = r"(D_[0-9A-Fa-f]{6,8})";

fn lit(t: &str) -> Text {
    cs(t)
}

/// The other types a scalar of declared type `t` is tried with, never a narrower one: reading or writing a word global as a
/// halfword or a byte is another program (a relocation base became `extern s16 D_03000000;` and scored better on its way to
/// nothing). Where the target does load it narrower, `field_width_repairs` says so from the target's own instructions.
fn scalars_of(t: &[char]) -> &'static [&'static str] {
    match st(t).as_str() {
        "M2C_UNK" => &["u32", "s32", "f32"],
        "s32" => &["u32", "f32"],
        "u32" => &["s32"],
        "s16" => &["u16"],
        "u16" => &["s16"],
        "s8" => &["u8"],
        "u8" => &["s8"],
        _ => &["u8"],
    }
}

fn table_index(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let mut result = vec![];
    let head = &clean[..sp.0];
    let func = &clean[sp.0..sp.1];
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:M2C_UNK|s32|u32|f32)\s+{D}\s*;")), head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let mut uses: Vec<Edit> = vec![];
        let pat = re(&format!(r"\*\s*\(\s*&\s*{}\s*\+\s*(?=\()", esc(&name)));
        for u in finditer(&pat, func, 0, func.len()) {
            let start = sp.0 + u[0].unwrap();
            let index = sp.0 + u[1].unwrap();
            let paren = start + clean[start..].iter().position(|&c| c == '(').unwrap();
            let outer_end = close_paren(clean, paren);
            let index_end = close_paren(clean, index);
            let scaled = index_end.filter(|&e| e != 0).and_then(|e| fullmatch(&[&cs(r"\((.+?)\s*\*\s*4\s*\)")], DOTALL, &clean[index..e.max(index)]));
            let ok = match (&scaled, index_end, outer_end) {
                (Some(_), Some(ie), Some(oe)) => ie + 1 == oe && strip(&clean[ie..oe]) == [')'],
                _ => false,
            };
            if !ok {
                uses.clear();
                break;
            }
            let sc = scaled.unwrap();
            let len = group(&clean[index..index_end.unwrap()], &sc, 1).len();
            let mut r = name.clone();
            r.push('[');
            r.extend_from_slice(&source[index + 1..index + 1 + len]);
            r.push(']');
            uses.push((start, outer_end.unwrap(), r));
        }
        let count = finditer(&re(&format!(r"\b{}\b", esc(&name))), func, 0, func.len()).len();
        if !uses.is_empty() && count == uses.len() {
            for typ in ["f32", "s32", "u32"] {
                let mut e = uses.clone();
                e.push((decl[0].unwrap(), decl[1].unwrap(), cs(&format!("extern {typ} {}[];", st(&name)))));
                result.push(("global_table_index", edit(source, &e)));
            }
        }
    }
    result
}

fn byte_tables(source: &[char], clean: &[char]) -> Vec<Fam> {
    let mut result = vec![];
    let pat = re_m(&format!(r"^([ \t]*extern\s+)(char|s8|u8)(\s+D_[0-9A-Fa-f]{{6,8}}\s*\[\s*\]\s*;)"));
    for decl in finditer(&pat, clean, 0, clean.len()) {
        let t = st(group(clean, &decl, 2));
        let types: &[&str] = match t.as_str() {
            "char" => &["u8", "s8"],
            "s8" => &["u8"],
            _ => &["s8"],
        };
        let (a, b) = span(&decl, 2);
        for typ in types {
            result.push(("byte_table_signedness", edit(source, &[(a, b, cs(typ))])));
        }
    }
    result
}

fn address_tables(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let mut result = vec![];
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:M2C_UNK|s32|u8|s8|char)\s+{D}\s*;")), head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let n = esc(&name);
        let hits = finditer(&re(&format!(r"(?&)\s*{n}\b")), body, 0, body.len());
        if hits.is_empty() || hits.len() != finditer(&re(&format!(r"\b{n}\b")), body, 0, body.len()).len() {
            continue;
        }
        let uses: Vec<Edit> = hits.iter().map(|h| (sp.0 + h[0].unwrap(), sp.0 + h[1].unwrap(), name.clone())).collect();
        for typ in ["u8", "s8"] {
            let mut e = uses.clone();
            e.push((decl[0].unwrap(), decl[1].unwrap(), cs(&format!("extern {typ} {}[];", st(&name)))));
            result.push(("global_address_table", edit(source, &e)));
        }
    }
    result
}

fn scalar_types(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    let pat = re_m(&format!(r"^[ \t]*extern\s+(M2C_UNK|s32|u32|s16|u16|s8|u8|char)\s+{D}\s*;"));
    let found: Vec<_> = finditer(&pat, head, 0, head.len())
        .into_iter()
        .filter(|d| re(&format!(r"\b{}\b", esc(group(head, d, 2)))).search(body, 0).is_some())
        .collect();
    let mut result = vec![];
    for d in &found {
        let (a, b) = span(d, 1);
        for typ in scalars_of(group(head, d, 1)) {
            result.push(("global_scalar_type", edit(source, &[(a, b, cs(typ))])));
        }
    }
    // every s8 stored with 0x80..0xFF at once: `-1` is another instruction than the target's `li 0xff`
    let high: Vec<Edit> = found
        .iter()
        .filter(|d| group(head, d, 1) == &cs("s8")[..])
        .filter(|d| {
            let n = esc(group(head, d, 2));
            re(&format!(r"(?<![\w.>]){n}\s*=\s*(?:0[xX](?:000000)?[89A-Fa-f][0-9A-Fa-f]|12[89]|1[3-9]\d|2[0-4]\d|25[0-5])\s*;"))
                .search(body, 0)
                .is_some()
        })
        .map(|d| { let (a, b) = span(d, 1); (a, b, cs("u8")) })
        .collect();
    if high.len() > 1 && high.len() < found.iter().filter(|d| group(head, d, 1) == &cs("s8")[..]).count() {
        result.push(("global_scalar_type", edit(source, &high)));
    }
    let mut declared: Vec<Text> = vec![];
    for d in &found {
        let t = group(head, d, 1).to_vec();
        if !declared.contains(&t) {
            declared.push(t);
        }
    }
    for t in declared {
        let grp: Vec<_> = found.iter().filter(|d| group(head, d, 1) == &t[..]).collect();
        if grp.len() > 1 {
            for typ in scalars_of(&t) {
                let e: Vec<Edit> = grp.iter().map(|d| { let (a, b) = span(d, 1); (a, b, cs(typ)) }).collect();
                result.push(("global_scalar_type", edit(source, &e)));
            }
        }
    }
    result
}

/// A narrow extern scalar (`s8`/`u8`/`s16`/`u16`, any name) whose function reads it only in ways its signedness can't
/// change, as the other signedness at the same width: `G & K` with `K` below the sign bit, `G == 0` / `G != 0`, and
/// whole-statement writes (`G = e;`, `G += e;`, `G++;`), which store the same bits either way. The type still changes
/// what GCC builds: #db31, an N64 scene loop (SN GCC 2.7.2 `-O2`) whose `while (!(F & 7) || (F & 8) || ...)` exit test
/// is 19 RTL insns for a `u16` F, copied before the loop by jump.c's `duplicate_loop_exit_test` (limit 20), and 22 for
/// an `s16` F, left for loop.c to hoist all eight invariants as the target did (5468 -> 0). A global read any other way
/// (compared, shifted, widened) is left alone: there the flip would change the program.
fn signedness_flips(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    let pat = re_m(r"^[ \t]*extern\s+(?:volatile\s+)?(s8|u8|s16|u16)\s+([A-Za-z_]\w*)\s*;");
    let mask = re(r"\s*&(?![&=])\s*(0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*(?![\w.])\s*(?=[)&|;,?:!=<>])");
    let zero = re(r"\s*[!=]=\s*0[uUlL]*(?![\w.])\s*(?=[)&|;,?:])");
    let write = re(r"\s*(?:[-+&|^]?=(?!=)|\+\+\s*;|--\s*;)");
    let mut out = vec![];
    for d in finditer(&pat, head, 0, head.len()) {
        let ty = st(group(head, &d, 1));
        let name = group(head, &d, 2).to_vec();
        let limit: u128 = if ty.ends_with('8') { 0x7F } else { 0x7FFF };
        let hits = finditer(&re(&format!(r"\b{}\b", esc(&name))), body, 0, body.len());
        if hits.is_empty() {
            continue;
        }
        let safe = hits.iter().all(|h| {
            let (at, end) = (h[0].unwrap(), h[1].unwrap());
            let before: String = body[..at].iter().collect::<String>().trim_end().to_string();
            let statement = before.is_empty() || before.ends_with([';', '{', '}']);
            if (before.ends_with("++") || before.ends_with("--")) && {
                let b = before[..before.len() - 2].trim_end();
                b.is_empty() || b.ends_with([';', '{', '}'])
            } {
                return re(r"\s*;").match_at(body, end).is_some();
            }
            if statement && write.match_at(body, end).is_some() {
                return true;
            }
            let last = before.chars().last();
            let assigned = last == Some('=') && !before[..before.len() - 1].ends_with(['=', '!', '<', '>']);
            let operand = matches!(last, Some('(') | Some(',') | Some('?') | Some(':') | Some('!') | Some(';') | Some('{') | Some('}'))
                || before.ends_with("&&")
                || before.ends_with("||")
                || assigned;
            if !operand || before.ends_with("->") || before.ends_with('.') {
                return false;
            }
            if let Some(m) = mask.match_at(body, end) {
                let k = st(group(body, &m, 1));
                let value = if let Some(hex) = k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) {
                    u128::from_str_radix(hex, 16).ok()
                } else {
                    k.parse::<u128>().ok()
                };
                return value.is_some_and(|v| v <= limit);
            }
            zero.match_at(body, end).is_some()
        });
        if !safe {
            continue;
        }
        let flipped = if let Some(rest) = ty.strip_prefix('u') { format!("s{rest}") } else { format!("u{}", &ty[1..]) };
        let (a, b) = span(&d, 1);
        out.push(("global_scalar_type", edit(source, &[(a, b, cs(&flipped))])));
    }
    out
}

fn read_widths(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    let mut per_table: Vec<Vec<usize>> = vec![];
    let before = re(r"[\w)\]]\s*$");
    for decl in finditer(&re_m(&format!(r"^[ \t]*extern\s+(?:volatile\s+)?(?:char|u8|s8)\s+{D}\s*\[\s*\]\s*;")), head, 0, head.len()) {
        let mut sites = vec![];
        let pat = re(&format!(r"\*\s*\(\s*{}\s*\+", esc(group(head, &decl, 1))));
        for hit in finditer(&pat, body, 0, body.len()) {
            let start = sp.0 + hit[0].unwrap();
            if before.search(&clean[..start], 0).is_none() {
                sites.push(start);
            }
        }
        if !sites.is_empty() {
            per_table.push(sites);
        }
    }
    let edits = |starts: &[usize], typ: &str| -> Vec<Edit> {
        starts.iter().map(|&a| (a, a + clean[a..].iter().position(|&c| c == '(').unwrap() + 1, cs(&format!("*({typ} *)(")))).collect()
    };
    let mut result = vec![];
    for typ in ["u16", "s16"] {
        if per_table.len() > 1 {
            let all: Vec<usize> = per_table.iter().flatten().copied().collect();
            result.push(("table_read_width", edit(source, &edits(&all, typ))));
        }
        for sites in &per_table {
            result.push(("table_read_width", edit(source, &edits(sites, typ))));
        }
    }
    for sites in &per_table {
        if sites.len() > 1 {
            for &site in sites {
                result.push(("table_read_width", edit(source, &edits(&[site], "u16"))));
            }
        }
    }
    result
}

fn first_element(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let mut result = vec![];
    let pat = re_m(r"^[ \t]*extern\s+(?:s32|u32|s16|u16|s8|u8|f32)\s+([A-Za-z_]\w*)\s*;");
    let (opens, closes) = (re(r"(?:\(|,)\s*$"), re(r"\s*[,)]"));
    for decl in finditer(&pat, head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let uses = finditer(&re(&format!(r"\b{}\b", esc(&name))), clean, 0, clean.len());
        if uses.len() != 2 {
            continue;
        }
        let (us, ue) = span(&uses[1], 0);
        if !(sp.0 <= us && us < sp.1) {
            continue;
        }
        if opens.search(&clean[sp.0..us], 0).is_none() || closes.match_at(&clean[ue..sp.1], 0).is_none() {
            continue;
        }
        let at = decl[3].unwrap();
        let mut repl = name.clone();
        repl.extend(cs("[0]"));
        result.push(("global_first_element", edit(source, &[(at, at, cs("[]")), (us, ue, repl)])));
    }
    result
}

fn first_element_reads(source: &[char], clean: &[char], sp: (usize, usize)) -> Vec<Fam> {
    let head = &clean[..sp.0];
    let mut result = vec![];
    let pat = re_m(r"^[ \t]*extern\s+(?:s32|u32|s16|u16|s8|u8|f32|char)\s+([A-Za-z_]\w*)\s*;");
    let read_before = re(r"(?:[(,!]|&&|\|\||[=!<>]=|[<>?:+\-*/%|^]|\breturn|\bif)\s*$|[^&=+\-*/%|^<>!]=\s*$");
    let read_after = re(r"\s*(?:[,);?:]|&&|\|\||[=!<>]=|[<>|^&+\-*/%](?![=+\-])|$)");
    let volatile_read = re(r"\*\s*\(\s*volatile\s+(?:s8|u8|s16|u16|s32|u32|f32|char)\s*\*\s*\)\s*&\s*$");
    let step = re(r"(?:\+\+|--)\s*$");
    for decl in finditer(&pat, head, 0, head.len()) {
        let name = group(head, &decl, 1).to_vec();
        let all = finditer(&re(&format!(r"\b{}\b", esc(&name))), clean, 0, clean.len());
        let uses: Vec<_> = all.into_iter().skip(1).collect();
        if uses.is_empty() || uses.iter().any(|u| !(sp.0 <= u[0].unwrap() && u[0].unwrap() < sp.1)) {
            continue;
        }
        let at = decl[3].unwrap();
        let mut edits: Option<Vec<Edit>> = Some(vec![(at, at, cs("[]"))]);
        for u in &uses {
            let (mut start, end) = span(u, 0);
            let prefix = &clean[sp.0..start];
            if let Some(v) = volatile_read.search(prefix, 0) {
                start = sp.0 + v[0].unwrap();
            } else if read_before.search(prefix, 0).is_none() || step.search(prefix, 0).is_some() {
                edits = None;
                break;
            }
            if read_after.match_at(&clean[end..sp.1.max(end)], 0).is_none() {
                edits = None;
                break;
            }
            let mut repl = name.clone();
            repl.extend(cs("[0]"));
            edits.as_mut().unwrap().push((start, end, repl));
        }
        if let Some(e) = edits {
            result.push(("global_first_element", edit(source, &e)));
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut tables = address_tables(source, &clean, sp);
    let mut extra = vec![];
    for (_, table) in tables.iter().take(2) {
        for (_, text) in local_inline_repairs::variants(table, name, 4) {
            extra.push(("global_address_table", text));
        }
    }
    tables.extend(extra);
    let single = first_element(source, &clean, sp);
    // The flips that can't change a value go first: the cap below cut them behind the other families' children.
    let mut out = signedness_flips(source, &clean, sp);
    out.extend(single.iter().cloned());
    for v in first_element_reads(source, &clean, sp) {
        if !single.contains(&v) {
            out.push(v);
        }
    }
    out.extend(table_index(source, &clean, sp));
    out.extend(read_widths(source, &clean, sp));
    out.extend(byte_tables(source, &clean));
    out.extend(tables);
    // A `D_` scalar's same-width flip is one of scalar_types' children too: kept once, where the flips put it.
    for child in scalar_types(source, &clean, sp) {
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out.truncate(20);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let _ = lit;
    match name {
        "global_array_repairs.variants" => Some(encode(&variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flips(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| *f == "global_scalar_type").map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn a_narrow_global_read_only_through_a_mask_below_its_sign_bit_flips_first() {
        let src = "extern u16 gFlags;\nextern s32 D_800400C0;\nvoid f(void) {\n    while (!(gFlags & 7) || (gFlags & 8) || ((gFlags & 1) && p < 0.99f)) {\n        g(D_800400C0);\n    }\n    gFlags = 0;\n    gFlags++;\n}\n";
        let all = variants(&cs(src), &cs("f"));
        assert_eq!(all[0].0, "global_scalar_type");
        assert_eq!(st(&all[0].1), src.replace("extern u16 gFlags;", "extern s16 gFlags;"));
        let s8 = "extern s8 gB;\nvoid f(void) {\n    if (gB != 0 && (gB & 0x40)) {\n        g();\n    }\n}\n";
        assert_eq!(flips(s8), [s8.replace("extern s8 gB;", "extern u8 gB;")]);
    }

    #[test]
    fn a_global_is_never_narrowed() {
        for (ty, tried) in [("s32", vec!["u32", "f32"]), ("u32", vec!["s32"]), ("s16", vec!["u16"]), ("u16", vec!["s16"])] {
            let src = format!("extern {ty} D_03000000;\nu32 f(u32 v) {{\n    return v + D_03000000;\n}}\n");
            assert_eq!(flips(&src), tried.iter().map(|t| src.replace(&format!("extern {ty}"), &format!("extern {t}"))).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_narrow_global_read_any_other_way_keeps_its_type() {
        for read in ["x = gFlags;", "if (gFlags & 0x8000) g();", "if (gFlags > 3) g();", "x = gFlags >> 2;", "x = (gFlags & 7) + gFlags;", "if (gFlags == 2) g();", "x = 1 + gFlags & 7;", "gFlags >>= 1;"] {
            let src = format!("extern u16 gFlags;\nvoid f(void) {{\n    {read}\n}}\n");
            assert!(flips(&src).is_empty(), "{read}: {:?}", flips(&src));
        }
    }
}
