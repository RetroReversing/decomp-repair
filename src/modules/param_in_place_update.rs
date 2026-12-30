//! param_in_place_update.py: a parameter masked or adjusted into a temporary, written back into the parameter itself.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|[su](?:8|16|32)|char|short|int|long)";

/// `re.sub(r'\s+', ' ', t)`.
fn squeeze_ws(t: &[char]) -> Text {
    let mut out = vec![];
    let mut prev = false;
    for &c in t {
        if py_isspace(c) {
            if !prev {
                out.push(' ');
            }
            prev = true;
        } else {
            out.push(c);
            prev = false;
        }
    }
    out
}

fn words(text: &[char], name: &[char]) -> Vec<usize> {
    let re = rx(&[&cs(r"(?<![\w.])"), &escape(name), &cs(r"(?!\w)")], 0);
    re.find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

fn in_loop(clean: &[char], start: usize, at: usize) -> bool {
    let re = rx(&[&cs(r"(?:\bdo|\bfor\s*\([^{};]*\)|\bwhile\s*\([^{};]*\))\s*$")], 0);
    let (mut depth, mut i) = (0, at);
    while i > start {
        i -= 1;
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth == 0 {
                if re.search(&clean[start.max(i.saturating_sub(120))..i], 0).is_some() {
                    return true;
                }
            } else {
                depth -= 1;
            }
        }
    }
    false
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `variants(source, name)`: `[(family, source)]`, at most 3 (distinct children).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let sig_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(([^)]*)\)\s*\{")], 0);
    let Some(sig) = sig_re.search(&clean[s0..s1], 0) else { return vec![] };
    let plist = grp(&clean[s0..s1], &sig, 1).unwrap().to_vec();
    let part_re = rx(&[&cs(r"\s*("), &cs(TYPE), &cs(r")\s+("), &cs(IDENT), &cs(r")\s*\Z")], 0);
    let mut params: Vec<(Text, Text)> = vec![];
    for part in plist.split(|&c| c == ',') {
        if let Some(h) = part_re.match_at(part, 0) {
            let (ty, nm) = (squeeze_ws(grp(part, &h, 1).unwrap()), grp(part, &h, 2).unwrap().to_vec());
            if let Some(p) = params.iter_mut().find(|p| p.0 == nm) {
                p.1 = ty;
            } else {
                params.push((nm, ty));
            }
        }
    }
    let body_start = s0 + sig[1].unwrap();
    let update = rx(
        &[&cs(r"^([ \t]*)("), &cs(IDENT), &cs(r")[ \t]*=[ \t]*\(?[ \t]*("), &cs(IDENT), &cs(r")[ \t]*(<<|>>|[&|^+\-])[ \t]*([^;{}\n]+);[ \t]*\n")],
        MULTILINE,
    );
    let ident_all = rx(&[&cs(IDENT)], 0);
    let lit = rx(&[&cs(r"\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\Z")], 0);
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&update, &clean, body_start, s1) {
        let (indent, temp, param, op, expr) = (
            grp(&clean, &hit, 1).unwrap(), grp(&clean, &hit, 2).unwrap(), grp(&clean, &hit, 3).unwrap(), grp(&clean, &hit, 4).unwrap(),
            grp(&clean, &hit, 5).unwrap(),
        );
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(ptype) = params.iter().find(|p| p.0 == param).map(|p| &p.1) else { continue };
        if temp == param || ident_all.find_all(expr).iter().any(|m| &expr[m[0].unwrap()..m[1].unwrap()] == temp) {
            continue;
        }
        if (op == ['+'] || op == ['-']) && lit.match_at(expr, 0).is_none() {
            continue;
        }
        let dec_re = rx(&[&cs(r"^[ \t]*("), &cs(TYPE), &cs(r")[ \t]+"), &escape(temp), &cs(r"[ \t]*;[ \t]*\n")], MULTILINE);
        let before = &clean[body_start..h0];
        let Some(declared) = dec_re.search(before, 0) else { continue };
        if &squeeze_ws(grp(before, &declared, 1).unwrap()) != ptype {
            continue;
        }
        if words(before, temp).len() != 1 || !words(&clean[h1..s1], param).is_empty() {
            continue;
        }
        if in_loop(&clean, body_start, h0) {
            continue;
        }
        let mut edited: Text = source[..body_start + declared[0].unwrap()].to_vec();
        edited.extend_from_slice(&source[body_start + declared[1].unwrap()..h0]);
        edited.extend_from_slice(indent);
        edited.extend_from_slice(param);
        edited.push(' ');
        edited.extend_from_slice(op);
        edited.extend(cs("= "));
        edited.extend_from_slice(strip(expr));
        edited.extend([';', '\n']);
        let rest = &source[h1..];
        let ren = rx(&[&cs(r"(?<![\w.])"), &escape(temp), &cs(r"(?!\w)")], 0);
        let mut at = 0;
        for m in ren.find_all(rest) {
            edited.extend_from_slice(&rest[at..m[0].unwrap()]);
            edited.extend_from_slice(param);
            at = m[1].unwrap();
        }
        edited.extend_from_slice(&rest[at..]);
        out.push(edited);
    }
    // `G -= (arg0 + 0x1F) & ~0xF;` where `arg0` is read nowhere else after: the step taken in the parameter first, as
    // the target's `addiu $a0, $a0, 0x1F` does
    let folded = rx(&[&cs(r"^([ \t]*)[^\n{}]*[^=!<>\n]=[^=\n{}]*(\([ \t]*("), &cs(IDENT), &cs(r")[ \t]*([+\-])[ \t]*(0[xX][0-9a-fA-F]+|\d+)[ \t]*\))[^\n{}]*;[ \t]*\n")], MULTILINE);
    for hit in finditer(&folded, &clean, body_start, s1) {
        let (indent, param) = (grp(&clean, &hit, 1).unwrap(), grp(&clean, &hit, 3).unwrap());
        let (h0, h1, a, b) = (hit[0].unwrap(), hit[1].unwrap(), hit[4].unwrap(), hit[5].unwrap());
        let body = &clean[body_start..s1.min(clean.len())];
        let taken = rx(&[&cs(r"(?&)\s*"), &escape(param), &cs(r"(?!\w)")], 0).search(body, 0).is_some();
        // (one that is read again, or in a loop, would see the step)
        // a narrow parameter would cut the sum short, and a `goto` can come back to a read
        let wide = params.iter().any(|p| p.0 == param && (p.1.contains(&'*') || matches!(p.1.iter().collect::<String>().as_str(), "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "long" | "unsigned long")));
        if !wide || rx(&[&cs(r"\bgoto\b")], 0).search(body, 0).is_some() || taken || words(&clean[h0..h1], param).len() != 1 || !words(&clean[h1..s1], param).is_empty() || in_loop(&clean, body_start, h0) {
            continue;
        }
        // a statement of a list: not the arm of an `if` with no braces
        if !matches!(strip(&clean[..h0]).last(), Some(';' | '{' | '}')) {
            continue;
        }
        let mut edited: Text = source[..h0].to_vec();
        edited.extend_from_slice(indent);
        edited.extend_from_slice(param);
        edited.push(' ');
        edited.extend_from_slice(grp(&clean, &hit, 4).unwrap());
        edited.extend(cs("= "));
        edited.extend_from_slice(grp(&clean, &hit, 5).unwrap());
        edited.extend([';', '\n']);
        edited.extend_from_slice(&source[h0..a]);
        edited.extend_from_slice(param);
        edited.extend_from_slice(&source[b..]);
        out.push(edited);
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.truncate(3);
    seen.into_iter().map(|t| (cs("param_in_place_update"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_in_place_update.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod folded_step_tests {
    use super::*;

    #[test]
    fn a_step_folded_into_a_mask_is_taken_in_the_dead_parameter() {
        let source = "extern s32 D_1;\nvoid f(s32 arg0) {\n    D_1 -= (arg0 + 0x1F) & ~0xF;\n}\n";
        let made: Vec<String> = variants(&cs(source), &cs("f")).iter().map(|v| v.1.iter().collect()).collect();
        assert!(made.iter().any(|t| t.contains("    arg0 += 0x1F;\n    D_1 -= arg0 & ~0xF;\n")), "{made:?}");
        // read again after
        let again = source.replace("& ~0xF;\n", "& ~0xF;\n    D_1 += arg0;\n");
        assert!(variants(&cs(&again), &cs("f")).is_empty());
    }
}
