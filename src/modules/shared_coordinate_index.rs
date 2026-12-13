//! shared_coordinate_index.py: share coordinate temporaries with a real masked record index on 32-bit MIPS.
//! Public Python-named function: `variants(source, name, header='', flags=None)` (`flags`: list or one string).
use super::cs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::paired_coordinate_address::{byte_record_index, definitions, re_ci};
use super::pattern_repairs::{close, finditer, group, re, slice, span, splice};
use super::pointer_pair_repairs::{pure, qualified_types};
use super::reuse_measured_index::inside_loop;
use super::wave24a_util::esc;
use super::wave31a_util::{mget, parse_flags};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "shared_coordinate_index";

fn sx(t: &[char]) -> String {
    t.iter().collect()
}

fn c(s: &str) -> Text {
    s.chars().collect()
}

/// `re.sub(pattern, repl, text, count=1)` (replacement has no escapes).
fn sub1(rx: &crate::pyre::Regex, text: &[char], repl: &[char]) -> Text {
    match rx.search(text, 0) {
        Some(m) => splice(text.to_vec(), &[(m[0].unwrap(), m[1].unwrap(), repl.to_vec())]),
        None => text.to_vec(),
    }
}

/// `re.sub(pattern, repl, text)` for a non-empty-matching pattern.
fn sub_all(rx: &crate::pyre::Regex, text: &[char], repl: &[char]) -> Text {
    let edits: Vec<Edit> = finditer(rx, text, 0, text.len()).iter().rev().map(|m| (m[0].unwrap(), m[1].unwrap(), repl.to_vec())).collect();
    splice(text.to_vec(), &edits)
}

fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let fl: Vec<String> = flags.iter().map(|f| sx(f)).collect();
    if !fl.iter().any(|f| f == "-mgp32")
        || fl.iter().any(|x| {
            ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@", "-mgp64"].iter().any(|p| x.starts_with(p)) || (x.starts_with("-mabi") && x != "-mabi=32" && x != "-mabi=o32")
        })
    {
        return vec![];
    }
    let clean = blank(source);
    let hclean = blank(header);
    let mut context = clean.clone();
    context.push('\n');
    context.extend_from_slice(&hclean);
    let q = qualified_types(&context);
    let mips = cs("mips");
    let types = [("u8", (8, false)), ("u16", (16, false)), ("u32", (32, false)), ("s32", (32, true))];
    if has(r"(?m)^\s*#\s*(?:include|import|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp|longjmp)\b", &clean)
        || has(r"(?m)^\s*#\s*(?:include|import)\b", &hclean)
        || types.iter().any(|(t, _)| q.contains(&cs(t)))
        || types.iter().any(|(t, v)| scalar(&cs(t), &context, Some(&mips), &[]) != Some(*v))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let macros = definitions(&context);
    if types.iter().any(|(t, _)| mget(&macros, &cs(t)).is_some()) {
        return vec![];
    }
    let from = clean[..part.opening].iter().rposition(|&ch| ch == '}').map_or(0, |p| p + 1);
    let active = slice(&clean, from, part.end).to_vec();
    let pat = re(r"\{\s*u32\s+(__repair_coord_offset(_\d+|))\s*,\s*(__repair_coord_base\2)\s*;\s*u16\s*\*\s*(__repair_coord_y\2)\s*;");
    let mut blocks: Vec<(Vec<Option<usize>>, usize)> = vec![];
    for m in finditer(&pat, &clean, part.opening, part.end) {
        let ms = m[0].unwrap();
        let Some(end) = close(&clean, ms, '{', '}').filter(|&e| e != 0) else { continue };
        if inside_loop(&clean, part.opening, ms) {
            continue;
        }
        let body = slice(&clean, m[1].unwrap(), end).to_vec();
        let (off, base, ptr) = (group(&clean, &m, 1), group(&clean, &m, 3), group(&clean, &m, 4));
        if mget(&macros, off).is_some()
            || mget(&macros, base).is_some()
            || mget(&macros, ptr).is_some()
            || has(&format!(r"(?&)\s*\(*\s*(?:{}|{})\b", esc(base), esc(ptr)), &body)
            || finditer(&re(&format!(r"\b{}\b", esc(base))), &body, 0, body.len()).len() != 3
            || finditer(&re(&format!(r"\b{}\b", esc(ptr))), &body, 0, body.len()).len() != 2
        {
            continue;
        }
        if !has(&format!(r"\b{}\s*=\s*\(u32\)\s*{IDENT}\s*;", esc(base)), &body)
            || !has(&format!(r"\b{}\s*=\s*\(u16\s*\*\)\s*\(\s*{}\s*\+\s*{}\s*\)", esc(ptr), esc(base), esc(off)), &body)
        {
            continue;
        }
        blocks.push((m, end));
    }
    if blocks.len() < 2 {
        return vec![];
    }
    let calls = re(&format!(
        r"({IDENT})\s*\(\s*({IDENT})\s*,\s*({IDENT})\s*\(([^(){{}};]+)\)\s*,\s*({IDENT})\s*\[\s*\(\s*({IDENT})\s*=\s*({IDENT})\s*\.\s*({IDENT})\s*,\s*\6\s*\)\s*\]\s*\[\s*1\s*\]"
    ));
    let obj_re = re_ci(&format!(r"\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*"));
    let mut result: Vec<(String, Text)> = vec![];
    for call in finditer(&calls, &clean, part.opening, part.end) {
        let cs0 = call[0].unwrap();
        let (draw, measure, margs, var, mac, field) = (group(&clean, &call, 1), group(&clean, &call, 3), group(&clean, &call, 4), group(&clean, &call, 6), group(&clean, &call, 7), group(&clean, &call, 8));
        if inside_loop(&clean, part.opening, cs0) || mget(&macros, draw).is_some() || mget(&macros, measure).is_some() {
            continue;
        }
        let mut index = mac.to_vec();
        index.push('.');
        index.extend_from_slice(field);
        if !byte_record_index(&index, &clean, &hclean, &macros, &active) {
            continue;
        }
        let Some(mdef) = mget(&macros, mac) else { continue };
        let Some(obj) = obj_re.match_at(&mdef.2, 0) else { continue };
        let (obj1, obj2) = (group(&mdef.2, &obj, 1).to_vec(), group(&mdef.2, &obj, 2).to_vec());
        let Some(opening) = clean[cs0..].iter().position(|&ch| ch == '(').map(|p| p + cs0) else { continue };
        let Some(finish) = close(&clean, opening, '(', ')').filter(|&e| e != 0) else { continue };
        if re(r"\s*;").match_at(&clean[finish.min(clean.len())..], 0).is_none() {
            continue;
        }
        let argtext = slice(&clean, opening + 1, finish - 1).to_vec();
        let args = split_args(&argtext);
        if args.len() < 3 || !has(&format!(r"\bs32\s+{}\s*\([^;{{}}]*\)\s*;", esc(measure)), &context) {
            continue;
        }
        let yarg = slice(&argtext, args[2].0, args[2].1).to_vec();
        let reset = re(&format!(r"\(\s*{v}\s*=\s*{m}\s*\.\s*{f}\s*,\s*{v}\s*\)", v = esc(var), m = esc(mac), f = esc(field)));
        let yarg = sub1(&reset, &yarg, &c("0"));
        let vword = re(&format!(r"\b{}\b", esc(var)));
        if !pure(&yarg, &macros, 0) || vword.search(&yarg, 0).is_some() {
            continue;
        }
        let others: Vec<(usize, usize)> = std::iter::once(args[0]).chain(args[3..].iter().copied()).collect();
        let margs_args = split_args(margs);
        if others.iter().any(|&(a, b)| vword.search(slice(&argtext, a, b), 0).is_some())
            || vword.search(margs, 0).is_some()
            || !others.iter().all(|&(a, b)| pure(slice(&argtext, a, b), &macros, 0))
            || !margs_args.iter().all(|&(a, b)| pure(slice(margs, a, b), &macros, 0))
        {
            continue;
        }
        for start in 0..blocks.len() - 1 {
            let (one, end1) = (&blocks[start].0, blocks[start].1);
            let (two, end2) = (&blocks[start + 1].0, blocks[start + 1].1);
            if !(end1 <= cs0 && finish <= two[0].unwrap()) {
                continue;
            }
            let names = ["__repair_shared_y", "__repair_shared_base", "__repair_width", "__repair_yval"];
            if names.iter().any(|n| has(&format!(r"\b{n}\b"), &context)) {
                continue;
            }
            let (ptr, base, width, yval) = (names[0], names[1], names[2], names[3]);
            let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, c(&format!("\n    u16 *{ptr};\n    u32 {base};")))];
            for (m, end) in [(one, end1), (two, end2)] {
                let (moff, mbase, mptr) = (group(&clean, m, 1), group(&clean, m, 3), group(&clean, m, 4));
                let mut block = slice(source, m[0].unwrap(), end).to_vec();
                block = sub1(&re(&format!(r"\bu32\s+{}\s*,\s*{}\s*;", esc(moff), esc(mbase))), &block, &c(&format!("u32 {};", sx(moff))));
                block = sub1(&re(&format!(r"\bu16\s*\*\s*{}\s*;", esc(mptr))), &block, &[]);
                block = sub_all(&re(&format!(r"\b{}\b", esc(mbase))), &block, &c(base));
                block = sub_all(&re(&format!(r"\b{}\b", esc(mptr))), &block, &c(ptr));
                edits.push((m[0].unwrap(), end, block));
            }
            let (a1, a2) = (args[1], args[2]);
            let measured = slice(source, opening + 1 + a1.0, opening + 1 + a1.1).to_vec();
            let yexpr = slice(source, opening + 1 + a2.0, opening + 1 + a2.1).to_vec();
            let fx = re(&format!(r"\b{}\s*\.\s*{}\b", esc(mac), esc(field)));
            let yexpr = sub1(&fx, &yexpr, &c(&format!("{}[(u32){ptr}].{}", sx(&obj1), sx(field))));
            let calltext = slice(source, cs0, finish).to_vec();
            let replacements: Vec<Edit> = vec![(opening + 1 + a1.0 - cs0, opening + 1 + a1.1 - cs0, c(width)), (opening + 1 + a2.0 - cs0, opening + 1 + a2.1 - cs0, c(yval))];
            let calltext = edit(&calltext, &replacements);
            let staged = format!("{{ s32 {width}, {yval}; {width} = {}; {ptr} = (u16 *)({} & 0xffff); {yval} = {}; {}; }}", sx(&measured), sx(&obj2), sx(&yexpr), sx(&calltext));
            let semi = re(r"\s*;").match_at(&clean[finish..], 0).unwrap()[1].unwrap();
            edits.push((cs0, finish + semi, c(&staged)));
            result.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    let _ = span;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_coordinate_index.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let Some(flags) = parse_flags(a[3]) else { return Some("ni".into()) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
