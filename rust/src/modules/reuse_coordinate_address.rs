//! reuse_coordinate_address.py: reuse a dead 32-bit scalar for a real staged coordinate address (MIPS O32 only).
//! Public Python-named function: `variants(source, name, header='', flags=None)` (`flags`: list or one string).
//! Shares `dead_after` / `inside_loop` with reuse_measured_index (made `pub` there).
use super::cs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::paired_coordinate_address::definitions;
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::pointer_pair_repairs::{qualified_types, Macros};
use super::reuse_measured_index::{dead_after, inside_loop};
use super::wave24a_util::esc;
use super::wave31a_util::{mget, parse_flags};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "reuse_coordinate_address";

fn find_sub(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

fn sx(t: &[char]) -> String {
    t.iter().collect()
}

/// `_after_resets(text, start, finish, name, macros)`.
fn after_resets(text: &[char], start: usize, finish: usize, name: &[char], macros: &Macros) -> Option<Text> {
    let mut later: Text = slice(text, start, finish).to_vec();
    let n = esc(name);
    let reset = re(&format!(r"\(\s*{n}\s*=\s*({IDENT})\s*\.\s*({IDENT})\s*,\s*{n}\s*\)"));
    let hits = finditer(&reset, &later, 0, later.len());
    for m in hits.iter().rev() {
        let mac = mget(macros, group(&later, m, 1))?;
        if mac.1.is_some() || re(&format!(r"\b{n}\b")).search(&mac.2, 0).is_some() {
            return None;
        }
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        for c in later[a..b].iter_mut() {
            *c = ' ';
        }
    }
    let mut out = text[..start.min(text.len())].to_vec();
    out.extend(later);
    out.extend_from_slice(&text[finish.min(text.len())..]);
    Some(out)
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let fl: Vec<String> = flags.iter().map(|f| f.iter().collect()).collect();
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
    if re(r"(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp|longjmp)\b").search(&clean, 0).is_some()
        || re(r"(?m)^\s*#\s*(?:include|import)\b").search(&hclean, 0).is_some()
        || ["s32", "u32", "u16"].iter().any(|t| q.contains(&cs(t)))
        || [("s32", (32, true)), ("u32", (32, false)), ("u16", (16, false))].iter().any(|(t, v)| scalar(&cs(t), &context, Some(&mips), &[]) != Some(*v))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let macros = definitions(&context);
    if ["s32", "u32", "u16"].iter().any(|t| mget(&macros, &cs(t)).is_some()) {
        return vec![];
    }
    let from = clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1);
    let active = slice(&clean, from, part.end).to_vec();
    let mut names: Vec<Text> = vec![];
    let region = slice(&clean, part.opening + 1, part.end).to_vec();
    for decl in finditer(&re(&format!(r"\bs32\s+({IDENT})\s*;")), &region, 0, region.len()) {
        let before = &region[..decl[0].unwrap()];
        let n = group(&region, &decl, 1).to_vec();
        let shadows = finditer(&re(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?=[;=,\[)])", esc(&n))), &active, 0, active.len()).len();
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() && shadows == 1 && mget(&macros, &n).is_none() {
            names.push(n);
        }
    }
    let pattern = re(r"\{\s*u32\s+(__repair_coord_offset(_\d+|))\s*,\s*(__repair_coord_base\2)\s*;\s*(u16\s*\*\s*(__repair_coord_x\2)\s*,\s*\*\s*(__repair_coord_y\2)\s*;)");
    let mut by_name: Vec<(Text, Vec<Vec<Edit>>)> = vec![];
    for m in finditer(&pattern, &clean, part.opening, part.end) {
        let ms = m[0].unwrap();
        if inside_loop(&clean, part.opening, ms) {
            continue;
        }
        let Some(end) = close(&clean, ms, '{', '}').filter(|&e| e != 0) else { continue };
        let body = slice(&clean, ms, end).to_vec();
        let (off, base, x, y) = (group(&clean, &m, 1), group(&clean, &m, 3), group(&clean, &m, 5), group(&clean, &m, 6));
        let order: Text = format!("do {{ {y} = (u16 *)({base} + {off}); }} while (0); {x} = (u16 *)({off} + {base});", y = sx(y), base = sx(base), off = sx(off), x = sx(x)).chars().collect();
        let Some(at) = find_sub(&body, &order) else { continue };
        if finditer(&re(&format!(r"\b{}\b", esc(x))), &body, 0, body.len()).len() != 3 {
            continue;
        }
        let tail = &body[at + order.len()..];
        let Some(use_) = re(&format!(r"\*\s*{}\b", esc(x))).search(tail, 0) else { continue };
        for n in &names {
            if re(&format!(r"\b{}\b", esc(n))).search(&body, 0).is_some() {
                continue;
            }
            let Some(masked) = after_resets(&clean, end, part.end, n, &macros) else { continue };
            if !dead_after(&masked, end, part.end, n, &macros) {
                continue;
            }
            let order_at = ms + at;
            let use_at = order_at + order.len() + use_[0].unwrap();
            let use_len = use_[1].unwrap() - use_[0].unwrap();
            let new: Text = format!("do {{ {n} = (s32)({off} + {base}); }} while (0); {y} = (u16 *)({base} + {off});", n = sx(n), off = sx(off), base = sx(base), y = sx(y)).chars().collect();
            let (ds, de) = span(&m, 4);
            let section: Vec<Edit> = vec![
                (ds, de, format!("u16 *{};", sx(y)).chars().collect()),
                (order_at, order_at + order.len(), new),
                (use_at, use_at + use_len, format!("*(u16 *){}", sx(n)).chars().collect()),
            ];
            match by_name.iter_mut().find(|(k, _)| k == n) {
                Some((_, v)) => v.push(section),
                None => by_name.push((n.clone(), vec![section])),
            }
            break;
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (_, edits) in &by_name {
        let e = &edits[..edits.len().min(3)];
        for item in e {
            out.push((FAMILY.to_string(), edit(source, item)));
        }
        for i in 0..e.len() {
            for j in i + 1..e.len() {
                let mut all = e[i].clone();
                all.extend(e[j].clone());
                out.push((FAMILY.to_string(), edit(source, &all)));
            }
        }
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reuse_coordinate_address.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let Some(flags) = parse_flags(a[3]) else { return Some("ni".into()) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
