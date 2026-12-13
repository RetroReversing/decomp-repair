//! masked_copy_counter_merge.py: a byte counter m2c wrote as a word counter plus a masked copy, merged into one narrow
//! counter (count-up and count-down). Complete, except that a number `int(x, 0)` rejects (a leading-zero decimal) or
//! beyond 128 bits answers `ni`, as the Python raises.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, grp, int0, span, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "masked_copy_counter_merge";
const COUNTDOWN: &str = "countdown_copy_merge";
const WORD: &str = r"(?:s32|u32|int|unsigned int|s16|u16|u8)";
const MASK_NUMBER: &str = r"(?:0[xX][fF]{2}(?:[fF]{2})?|255|65535)\b";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn mask_kind(m: &str) -> Option<&'static str> {
    match m.to_lowercase().as_str() {
        "0xff" | "255" => Some("u8"),
        "0xffff" | "65535" => Some("u16"),
        _ => None,
    }
}

fn num(s: &[char]) -> Result<u128, ()> {
    int0(s)?.ok_or(())
}

fn depth(t: &[char]) -> i64 {
    t.iter().filter(|&&c| c == '{').count() as i64 - t.iter().filter(|&&c| c == '}').count() as i64
}

fn overlaps(edits: &[(usize, usize, Text)]) -> bool {
    edits.iter().enumerate().any(|(i, (a, b, _))| edits[i + 1..].iter().any(|(a2, b2, _)| a < b2 && b > a2))
}

fn countdown(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\bgoto\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let (base, end) = (part.opening, part.end);
    let mut out = vec![];
    let tail_re = re(&format!(r"(?<![\w.>])(?P<c>{IDENT})\s*=\s*(?P<w>{IDENT})(?:\s*&\s*(?P<m>{MASK_NUMBER}))?\s*;(?=\s*\}}$)"));
    let masked_free = re(&format!(r"\bdo\s*\{{"));
    for lp in masked_free.find_all(slice(clean, base, end)) {
        let brace = base + lp[1].unwrap() - 1;
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        let Some(tail) = tail_re.search(&clean[..stop], brace) else { continue };
        let c = grp(clean, &tail, 1).unwrap().to_vec();
        let w = grp(clean, &tail, 2).unwrap().to_vec();
        let (cn, wn) = (st(&c), st(&w));
        let (tail_s, tail_e) = span(&tail, 0);
        let body = slice(clean, brace, stop);
        let steps = re(&format!(r"(?<![\w.>]){wn}\s*(?:-=\s*1\s*;|--\s*;)")).find_all(body);
        let moves = re(&format!(
            r"(?<![\w.>])(?:{cn}|{wn})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){cn}\s*(?:\+\+|--)|(?:\+\+|--)\s*(?:{cn}|{wn})\b|(?<![\w.>]){wn}\s*\+\+|(?&)\s*(?:{cn}|{wn})\b"
        ))
        .find_all(body)
        .len();
        if c == w || steps.len() != 1 || moves != 2 {
            continue;
        }
        let step_at = brace + steps[0][0].unwrap();
        let step_end = brace + steps[0][1].unwrap();
        let ends = matches!(rstrip(&clean[..step_at]).last(), Some(';') | Some('{') | Some('}'));
        if depth(slice(clean, brace, step_at)) != 1
            || step_end > tail_s
            || re(&format!(r"(?<![\w.>]){wn}\b|\b(?:break|continue)\b")).search(slice(clean, step_end, tail_s), 0).is_some()
            || !ends
        {
            continue;
        }
        let lead_end = base + lp[0].unwrap();
        let Some(init) = re(&format!(r"(?<![\w.>]){cn}\s*=\s*(?P<n>{NUMBER})(?:\s*&\s*(?:{MASK_NUMBER}))?\s*;(?=\s*$)")).search(slice(clean, base, lead_end), 0) else { continue };
        let (init_at, init_end) = (base + init[0].unwrap(), base + init[1].unwrap());
        let sub = slice(clean, base, init_at);
        let writes = re(&format!(r"(?<![\w.>]){wn}\s*=(?!=)\s*(?P<v>[^;]*);")).find_all(sub);
        let Some(lastw) = writes.last() else { continue };
        let v = strip(grp(sub, lastw, 1).unwrap()).to_vec();
        if fullmatch(&[&cs(NUMBER)], 0, &v).is_none() {
            continue;
        }
        let trim = |t: &[char]| -> Text {
            let mut t = t.to_vec();
            while matches!(t.last(), Some('u') | Some('U')) {
                t.pop();
            }
            t
        };
        let nn = grp(slice(clean, base, lead_end), &init, 1).unwrap().to_vec();
        if num(&trim(&v))? != num(&trim(&nn))? {
            continue;
        }
        let region = slice(clean, stop, end);
        if let Some(later) = re(&format!(r"(?<![\w.>]){cn}\b")).search(region, 0) {
            if re(&format!(r"{cn}\s*=(?!=)")).match_at(region, later[0].unwrap()).is_none() {
                continue;
            }
        }
        let whole_region = slice(clean, base, end);
        let Some(decl) = re_m(&format!(r"^(?P<lead>[ \t]*)(?P<type>{WORD})[ \t]+{wn}[ \t]*;")).search(whole_region, 0) else { continue };
        let dtype = st(grp(whole_region, &decl, 2).unwrap());
        let mask = grp(clean, &tail, 3).map(st);
        let mut kind: Option<&str> = mask.as_deref().and_then(mask_kind);
        if mask.is_some() && kind.is_none() {
            continue;
        }
        if kind.is_none() && dtype != "u8" && dtype != "u16" {
            continue;
        }
        let kind: String = kind.take().map(String::from).unwrap_or_else(|| dtype.clone());
        let mut edits: Vec<(usize, usize, Text)> = vec![(init_at, init_end, vec![]), (step_at, step_end, vec![]), (tail_s, tail_e, cs(&format!("{wn} -= 1;")))];
        let masked = re(&format!(r"\(\s*{wn}\s*&\s*(?:{MASK_NUMBER})\s*\)|(?<![\w.>]){wn}\s*&\s*(?:{MASK_NUMBER})"));
        let mut whole: Vec<(usize, usize)> = vec![];
        for m in finditer(&masked, clean, base, end) {
            let (ms, me) = span(&m, 0);
            if tail_s <= ms && ms < tail_e {
                continue;
            }
            let text = &clean[ms..me];
            let nums = re(MASK_NUMBER).find_all(text);
            let last = nums.last().unwrap();
            if mask_kind(&st(&text[last[0].unwrap()..last[1].unwrap()])) == Some(kind.as_str()) {
                whole.push((ms, me));
            }
        }
        if dtype != kind {
            let reads: Vec<usize> = re(&format!(r"(?<![\w.>]){wn}\b")).find_all(whole_region).iter().map(|m| m[0].unwrap()).collect();
            let mut allowed = whole.clone();
            allowed.extend([(step_at, step_end), (tail_s, tail_e), (base + decl[0].unwrap(), base + decl[1].unwrap())]);
            for m in re(&format!(r"(?<![\w.>]){wn}\s*=(?!=)\s*{NUMBER}\s*;")).find_all(whole_region) {
                allowed.push((base + m[0].unwrap(), base + m[1].unwrap()));
            }
            if reads.iter().any(|at| !allowed.iter().any(|(a, b)| *a <= base + at && base + at < *b)) {
                continue;
            }
            let mut r = grp(whole_region, &decl, 1).unwrap().to_vec();
            r.extend(cs(&format!("{kind} {wn};")));
            edits.push((base + decl[0].unwrap(), base + decl[1].unwrap(), r));
        }
        for (a, b) in &whole {
            edits.push((*a, *b, w.clone()));
        }
        for m in re(&format!(r"(?<![\w.>]){cn}\b")).find_all(body) {
            let at = brace + m[0].unwrap();
            if !(tail_s <= at && at < tail_e) {
                edits.push((at, brace + m[1].unwrap(), w.clone()));
            }
        }
        if overlaps(&edits) {
            continue;
        }
        out.push((COUNTDOWN.to_string(), edit(source, &edits)));
    }
    out.truncate(3);
    Ok(out)
}

fn countup(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out: Vec<(String, Text)> = vec![];
    let step_re = re(&format!(
        r"(?P<inc>\b(?P<w>{IDENT})\s*(?:\+=\s*1|\+\+)\s*;)\s*(?P<mask>\b(?P<c>{IDENT})\s*=\s*\2\s*&\s*(?P<m>0[xX][fF]{{2}}(?:[fF]{{2}})?|255|65535)\s*;)"
    ));
    let body = slice(clean, part.opening, part.end);
    for step in finditer(&step_re, clean, 0, part.end) {
        if step[0].unwrap() < part.opening {
            continue;
        }
        let w = grp(clean, &step, 2).unwrap().to_vec();
        let c = grp(clean, &step, 4).unwrap().to_vec();
        let (wn, cn) = (st(&w), st(&c));
        let kind = mask_kind(&st(grp(clean, &step, 5).unwrap()));
        let Some(kind) = kind else { continue };
        if w == c || re(&format!(r"(?<![\w.>]){wn}\b")).find_all(body).len() != 4 {
            continue;
        }
        let decl = re_m(&format!(r"^[ \t]*{WORD}[ \t]+{wn}[ \t]*;[ \t]*\n")).search(body, 0);
        let init = re_m(&format!(r"^[ \t]*{wn}[ \t]*=[ \t]*(?P<n>0[xX][0-9a-fA-F]+|\d+)[ \t]*;[ \t]*\n")).search(body, 0);
        let cdecl = re_m(&format!(r"^(?P<lead>[ \t]*){WORD}([ \t]+){cn}[ \t]*;")).search(body, 0);
        let cinit = re(&format!(r"(?<![\w.>]){cn}\s*=\s*(?P<n>0[xX][0-9a-fA-F]+|\d+)(?:\s*&\s*(?:0[xX][0-9a-fA-F]+|\d+))?\s*;")).search(body, 0);
        let (Some(decl), Some(init), Some(cdecl), Some(cinit)) = (decl, init, cdecl, cinit) else { continue };
        if num(grp(body, &init, 1).unwrap())? != num(grp(body, &cinit, 1).unwrap())? {
            continue;
        }
        let base = part.opening;
        let mut lead = grp(body, &cdecl, 1).unwrap().to_vec();
        lead.extend(cs(&format!("{kind} {cn};")));
        let edits: Vec<(usize, usize, Text)> = vec![
            (base + decl[0].unwrap(), base + decl[1].unwrap(), vec![]),
            (base + init[0].unwrap(), base + init[1].unwrap(), vec![]),
            (base + cdecl[0].unwrap(), base + cdecl[1].unwrap(), lead),
            (span(&step, 1).0, span(&step, 3).1, cs(&format!("{cn} += 1;"))),
        ];
        if overlaps(&edits) {
            continue;
        }
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out.truncate(3);
    Ok(out)
}

/// `variants(source, name)`. `Err`: the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let mut a = countup(source, name)?;
    a.extend(countdown(source, name)?);
    Ok(a)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_copy_counter_merge.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
