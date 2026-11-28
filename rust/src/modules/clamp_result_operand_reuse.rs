//! clamp_result_operand_reuse.py: an `if (x < N) r = A; else r = B;` clamp folded into the operand's own local.
//! Complete for every argument.
use super::csource::sub_with;
use super::integer_repair_support::{edit, locals_for, refs, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, rfind_ch, span, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "clamp_result_operand_reuse";
const LIMIT: usize = 4;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `re.sub(r'\s+', ' ', text)`.
fn collapse(t: &[char]) -> Text {
    let mut out = vec![];
    let mut gap = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !gap {
                out.push(' ');
            }
            gap = true;
        } else {
            gap = false;
            out.push(c);
        }
    }
    out
}

fn single(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let plain = re_m(&format!(r"^([ \t]*)register[ \t]+(?=(?:s|u)(?:8|16|32)[ \t]+{IDENT}[ \t]*;)"));
    let source: Text = sub_with(&plain, source, |t, m| grp(t, &m.to_vec(), 1).unwrap().to_vec());
    let source = &source[..];
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let decls = locals_for(&part);
    let find_decl = |n: &[char]| decls.iter().rev().find(|d| d.name(&part) == n);
    let clamp_re = re(&format!(
        r"if\s*\(\s*(({IDENT})\s*(?:<=|>=|<|>)\s*{NUMBER})\s*\)\s*\{{?\s*({IDENT})\s*=\s*([^;{{}}]+);\s*\}}?\s*else\s*\{{?\s*({IDENT})\s*=\s*([^;{{}}]+);\s*\}}?"
    ));
    let write = re(r"\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=)");
    let mut out = vec![];
    let clean = &part.clean;
    for clamp in finditer(&clamp_re, clean, part.opening + 1, part.end) {
        let g = |n: usize| grp(clean, &clamp, n).unwrap();
        let (operand, result) = (g(2), g(3));
        if g(5) != result || operand == result {
            continue;
        }
        let (Some(od), Some(rd)) = (find_decl(operand), find_decl(result)) else { continue };
        if collapse(od.type_(&part)) != collapse(rd.type_(&part)) {
            continue;
        }
        let mut both = g(4).to_vec();
        both.push(' ');
        both.extend_from_slice(g(6));
        if re(&format!(r"\b{}\b", esc(result))).search(&both, 0).is_some() {
            continue;
        }
        let mentions = refs(&part, rd);
        let writes: Vec<usize> = mentions.iter().filter(|m| write.match_at(clean, m.1).is_some()).map(|m| m.0).collect();
        if mentions.is_empty() || mentions[0].0 != span(&clamp, 3).0 || writes.len() != 2 || writes[1] != span(&clamp, 5).0 {
            continue;
        }
        let uses = refs(&part, od);
        let cstart = clamp[0].unwrap();
        let cend = clamp[1].unwrap();
        let before: Vec<&(usize, usize)> = uses.iter().filter(|m| m.0 < cstart).collect();
        if before.is_empty() || uses.iter().any(|m| m.0 >= cend) {
            continue;
        }
        let b0 = before[0];
        if !(re(r"\s*=(?!=)").match_at(slice_from(clean, b0.1), 0).is_some() && re(r"[;{}]\s*\Z").search(slice(clean, 0, b0.0), 0).is_some()) {
            continue;
        }
        let sets: Vec<Text> = [4usize, 6].iter().map(|&n| strip(slice(source, span(&clamp, n).0, span(&clamp, n).1)).to_vec()).collect();
        let (c1s, c1e) = span(&clamp, 1);
        let mut rep: Text = operand.to_vec();
        for piece in [cs(" = ("), source[c1s..c1e].to_vec(), cs(") ? ("), sets[0].clone(), cs(") : ("), sets[1].clone(), cs(");")] {
            rep.extend(piece);
        }
        let mut edits: Vec<Edit> = vec![(cstart, cend, rep)];
        edits.extend(mentions.iter().filter(|m| m.0 > cend).map(|m| (m.0, m.1, operand.to_vec())));
        let start = rfind_ch(clean, '\n', 0, rd.start).map_or(0, |p| p + 1);
        let tail = re(r"[ \t]*\n").match_at(slice_from(clean, rd.end), 0).map(|m| m[1].unwrap());
        let whole = tail.is_some() && strip(slice(clean, start, rd.start)).is_empty();
        edits.push((if whole { start } else { rd.start }, rd.end + if whole { tail.unwrap() } else { 0 }, vec![]));
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let children = single(source, name);
    let mut out = children.clone();
    if children.len() > 1 {
        let (mut text, mut applied) = (source.to_vec(), 0);
        for _ in 0..LIMIT {
            let step = single(&text, name);
            let Some(first) = step.into_iter().next() else { break };
            text = first.1;
            applied += 1;
        }
        if applied > 1 && children.iter().all(|(_, c)| *c != text) {
            out.push((cs(&format!("{FAMILY}_all")), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_result_operand_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
