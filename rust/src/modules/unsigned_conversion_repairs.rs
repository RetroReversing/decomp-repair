//! unsigned_conversion_repairs.py: m2c's expansion of a float converted to an unsigned integer, written back as the
//! conversion. Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_unsigned_conversion";
const SCHEDULING: &str = "float_unsigned_conversion_scheduling";
const IDENT: &str = r"[A-Za-z_]\w*";
const BIG: &str = r"2\.1474836e9f";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn strip(t: &[char]) -> &[char] {
    super::pattern_repairs::lstrip(rstrip(t))
}
fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

/// `_cast_store(arms, flt)`.
fn cast_store(arms: [&[char]; 2], flt: &[char]) -> Option<Text> {
    let f = esc(flt);
    let top_re = full(&format!(
        r"\s*([^=;]+?)\s*=(?!=)\s*\(\s*(\w+)\s*\)\s*\(\s*\(s32\)\s*\(\s*{f}\s*-\s*2\.1474836e9f\s*\)\s*\|\s*0x80000000\s*\)\s*;\s*"
    ));
    let bottom_re = full(&format!(r"\s*([^=;]+?)\s*=(?!=)\s*\(\s*(\w+)\s*\)\s*\(s32\)\s*{f}\s*;\s*"));
    for (high, low) in [(arms[0], arms[1]), (arms[1], arms[0])] {
        let top = top_re.match_at(high, 0);
        let bottom = bottom_re.match_at(low, 0);
        if let (Some(top), Some(bottom)) = (top, bottom) {
            if strip(group(high, &top, 1)) == strip(group(low, &bottom, 1)) && group(high, &top, 2) == group(low, &bottom, 2) {
                return Some(cs(&format!("{} = ({}) (u32) {};", st(strip(group(high, &top, 1))), st(group(high, &top, 2)), st(flt))));
            }
        }
    }
    None
}

struct Condition {
    not: bool,
    float: Text,
    op: Text,
}

type Sites = Vec<Vec<Edit>>;

/// `_schedule_sites(...)`.
fn schedule_sites(source: &[char], condition: &Condition, arms: [&[char]; 2], ranges: [(usize, usize); 2], cond_span: (usize, usize), flipped: &mut Sites, isolated: &mut Sites) {
    if condition.op != cs(">=") || arms.iter().any(|a| re(r"\b(?:for|while|do|switch|break|continue)\b").search(a, 0).is_some()) {
        return;
    }
    let value = esc(&condition.float);
    let (high, low) = if condition.not { (1, 0) } else { (0, 1) };
    let pattern = re(&format!(
        r"\b({IDENT})\s*=\s*\(s32\)\s*\(\s*{value}\s*-\s*2\.1474836e9f\s*\)\s*;\s*(\1\s*=\s*\1\s*\|\s*0x80000000\s*;)"
    ));
    let Some(hit) = pattern.search(arms[high], 0) else { return };
    let result = esc(group(arms[high], &hit, 1));
    if re(&format!(r"\b{result}\s*=\s*\(s32\)\s*{value}\s*;")).search(arms[low], 0).is_none() {
        return;
    }
    let (start, end) = cond_span;
    if condition.not {
        let (bs, be) = span(&hit, 2);
        let (bit_start, bit_end) = (ranges[high].0 + bs, ranges[high].0 + be);
        let text = cs(&format!("do {{ {} }} while (0);", st(&source[bit_start..bit_end])));
        isolated.push(vec![(bit_start, bit_end, text)]);
    } else {
        let (a, b) = (ranges[0], ranges[1]);
        let cond = st(strip(&source[start..end]));
        flipped.push(vec![(start, end, cs(&format!("!({cond})"))), (a.0, a.1, source[b.0..b.1].to_vec()), (b.0, b.1, source[a.0..a.1].to_vec())]);
    }
}

/// `_schedule_variants(source, flipped, isolated)`.
fn schedule_variants(source: &[char], flipped: &Sites, isolated: &Sites) -> Vec<(String, Text)> {
    let mut paired: Vec<(String, Text)> = vec![];
    for flip in flipped {
        for fence in isolated {
            if !(flip[0].0 < fence[0].0 && fence[0].0 < flip[flip.len() - 1].1) {
                let mut e = flip.clone();
                e.extend(fence.iter().cloned());
                paired.push((SCHEDULING.into(), edit(source, &e)));
                if paired.len() == 4 {
                    return paired;
                }
            }
        }
    }
    let rest: Vec<&Vec<Edit>> = flipped.iter().chain(isolated.iter()).take(4 - paired.len()).collect();
    for changes in rest {
        paired.push((SCHEDULING.into(), edit(source, changes)));
    }
    paired
}

/// `_joined_arms(source, clean, opening, end)`.
fn joined_arms(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let pattern = r"if\s*\([^;{}]*?\)\s*\{\s*if\s*\(\s*(@I@)\s*>=\s*@B@\s*\)\s*\{\s*(@I@)\s*=\s*\1\s*-\s*@B@\s*;\s*goto\s+(@I@)\s*;\s*\}\s*goto\s+(@I@)\s*;\s*\}\s*(\1\s*=(?!=)[^;{}]+;)\s*if\s*\(\s*\1\s*>=\s*@B@\s*\)\s*\{\s*\2\s*=\s*\1\s*-\s*@B@\s*;\s*\3\s*:\s*(@I@)\s*=\s*\(?\s*\(s32\)\s*\2\s*\|\s*0x80000000\s*\)?\s*;\s*\}\s*else\s*\{\s*\4\s*:\s*\6\s*=\s*\(s32\)\s*\1\s*;\s*\}"
        .replace("@I@", IDENT)
        .replace("@B@", BIG);
    let joined = re(&pattern);
    let mut edits: Vec<Edit> = vec![];
    let region = slice(clean, opening, end);
    for hit in finditer(&joined, clean, opening, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let labels = [group(clean, &hit, 3), group(clean, &hit, 4)];
        let goto_count = |label: &[char]| re(&format!(r"\bgoto\s+{}\s*;", esc(label))).find_all(region).len();
        if labels.iter().any(|l| goto_count(l) != 1) {
            continue;
        }
        let paren = clean[hs..].iter().position(|&c| c == '(').map(|p| p + hs).unwrap();
        let condition_end = close_paren(clean, paren);
        let condition = match condition_end {
            Some(e) => &source[hs..e],
            None => &source[hs..],
        };
        let negate = &source[span(&hit, 5).0..span(&hit, 5).1];
        let (r, f) = (st(group(clean, &hit, 6)), st(group(clean, &hit, 1)));
        let text = format!("{} {{ {r} = (u32) {f}; }} else {{ {} {r} = (u32) {f}; }}", st(condition), st(negate));
        edits.push((hs, he, cs(&text)));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let mut result: Vec<(String, Text)> = vec![];
    if let Some(j) = joined_arms(source, &clean, opening, end) {
        result.push((FAMILY.into(), j));
    }
    let (mut flipped, mut isolated): (Sites, Sites) = (vec![], vec![]);
    let condition_re = re(&format!(
        r"^\s*(!\s*\(\s*)?(?:\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)\s*)?({IDENT})\s*(>=|<)\s*{BIG}\s*\)?\s*$"
    ));
    let assigned_re = re(&format!(r"(?:register\s+)?({IDENT})\s*=(?!=)"));
    let mask_re = re(r"&\s*(0[xX][fF]{2}|0[xX][fF]{4}|255|65535)\s*;");
    let big_text = cs("2.1474836e9f");
    let has_hash = clean[opening..end].contains(&'#');
    for hit in re(r"\bif\s*\(").find_all(slice(&clean, opening, end)) {
        let cond_open = opening + hit[1].unwrap() - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        if cond_close == 0 || !slice(&clean, cond_open, cond_close).windows(big_text.len()).any(|w| w == &big_text[..]) {
            continue;
        }
        let ctext = slice(&clean, cond_open + 1, cond_close - 1);
        let Some(cm) = condition_re.match_at(ctext, 0) else { continue };
        let condition = Condition {
            not: cm[2].is_some(),
            float: group(ctext, &cm, 2).to_vec(),
            op: group(ctext, &cm, 3).to_vec(),
        };
        let Some(then) = re(r"\s*\{").match_at(slice(&clean, cond_close, end), 0) else { continue };
        let then_open = cond_close + then[1].unwrap() - 1;
        let then_close = close(&clean, then_open, '{', '}');
        let other = then_close.and_then(|tc| re(r"\s*else\s*\{").match_at(slice(&clean, tc, end), 0));
        let (Some(tc), Some(other)) = (then_close, other) else { continue };
        let else_open = tc + other[1].unwrap() - 1;
        let Some(else_close) = close(&clean, else_open, '{', '}') else { continue };
        if else_close == 0 {
            continue;
        }
        let arms = [slice(&clean, then_open + 1, tc - 1), slice(&clean, else_open + 1, else_close - 1)];
        if arms.iter().any(|a| re(r"\b(?:goto|return|if)\b|[{}]").search(a, 0).is_some()) {
            continue;
        }
        if !has_hash {
            schedule_sites(
                source,
                &condition,
                arms,
                [(then_open + 1, tc - 1), (else_open + 1, else_close - 1)],
                (cond_open + 1, cond_close - 1),
                &mut flipped,
                &mut isolated,
            );
        }
        let mut targets: Vec<Text> = vec![];
        for arm in arms {
            for m in assigned_re.find_all(arm) {
                let v = group(arm, &m, 1).to_vec();
                if !targets.contains(&v) {
                    targets.push(v);
                }
            }
        }
        let flt = &condition.float;
        let src_arms = [slice(source, then_open + 1, tc - 1), slice(source, else_open + 1, else_close - 1)];
        let head: Text = source[..opening + hit[0].unwrap()].to_vec();
        if let Some(stored) = cast_store(src_arms, flt) {
            let mut text = head.clone();
            text.extend(stored);
            text.extend_from_slice(slice_from(source, else_close));
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.into(), text));
            }
            continue;
        }
        let joined_arms_text: Text = arms.iter().flat_map(|a| a.iter().copied()).collect();
        let has_big = |a: &[char]| a.windows(flt.len()).any(|w| w == &flt[..]);
        let marker = cs("0x80000000");
        if targets.len() != 1
            || !arms.iter().all(|a| flt.is_empty() || has_big(a))
            || !joined_arms_text.windows(marker.len()).any(|w| w == &marker[..])
        {
            continue;
        }
        let var = targets.pop().unwrap();
        let mut masks: Vec<u32> = vec![];
        for arm in arms {
            for m in mask_re.find_all(arm) {
                let t = group(arm, &m, 1);
                let v = if t[0] == '0' && (t[1] == 'x' || t[1] == 'X') { u32::from_str_radix(&st(&t[2..]), 16).unwrap() } else { st(t).parse().unwrap() };
                if !masks.contains(&v) {
                    masks.push(v);
                }
            }
        }
        if masks.len() > 1 {
            continue;
        }
        let mask = masks.pop();
        let mut forms: Vec<String> = vec![format!("{} = (u32) {}{};", st(&var), st(flt), mask.map_or(String::new(), |m| format!(" & 0x{m:X}")))];
        if let Some(m) = mask {
            let narrow = match m {
                0xFF => Some("u8"),
                0xFFFF => Some("u16"),
                _ => None,
            };
            if let Some(n) = narrow {
                forms.push(format!("{} = ({n}) (u32) {};", st(&var), st(flt)));
            }
        }
        for form in forms {
            let mut text = head.clone();
            text.extend(cs(&form));
            text.extend_from_slice(slice_from(source, else_close));
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.into(), text));
            }
        }
    }
    result.truncate(4);
    result.extend(schedule_variants(source, &flipped, &isolated));
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_conversion_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
