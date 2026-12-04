//! switch_shared_error_label.py: move a shared error tail into the switch case that jumps to it. Complete.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, span};
use super::run_weight_scope::statement_end;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "switch_shared_error_label";
const LIMIT: usize = 8;

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&context, 0).is_some() {
        return vec![];
    }
    let macro_re = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = finditer(&macro_re, &context, 0, context.len()).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let clean = &part.clean;
    let body_text = part.body().to_vec();
    let mut result = vec![];
    let label_re = re_m(&format!(r"^\s*({IDENT})\s*:(?!:)"));
    let store_pat = format!(r"\s*(?:do\s*\{{\s*)*{IDENT}\s*\[\s*{IDENT}\s*\]\s*=\s*{NUMBER}\s*;\s*(?:\}}\s*while\s*\(\s*0\s*\)\s*;\s*)*");
    let ident_re = re(IDENT);
    let inc_re = re(&format!(r"\s*({IDENT})\s*\+\+\s*;"));
    let arm_re = re(r"\s*}\s*else\s*\{\s*switch\s*\(");
    let head_re = re(r"\s*\{");
    let close_re = re(r"\s*\}");
    let decl_re = re(&format!(
        r"(?:^|[;{{}}:])\s*(?!(?:goto|return|break|continue|case|default)\b)(?:(?:const|volatile|static|register|unsigned|signed)\s+)*{IDENT}\s+\*?\s*{IDENT}\s*(?:[;=,\[])"
    ));
    for label in finditer(&label_re, &body_text, 0, body_text.len()) {
        let (l1s, _) = span(&label, 1);
        let tag = group(&body_text, &label, 1).to_vec();
        if macros.contains(&tag) || tag == cs("case") || tag == cs("default") {
            continue;
        }
        let start = part.opening + 1 + l1s;
        let store_start = part.opening + 1 + label[1].unwrap();
        let se = statement_end(clean, store_start, part.end);
        if se < 0 {
            continue;
        }
        let store_end = se as usize;
        let store = slice(clean, store_start, store_end);
        if fullmatch(&[&cs(&store_pat)], 0, store).is_none() {
            continue;
        }
        if count(store, '{') != count(store, '}') {
            continue;
        }
        let idents: BTreeSet<Text> = finditer(&ident_re, store, 0, store.len()).iter().map(|m| group(store, m, 0).to_vec()).collect();
        if idents.intersection(&macros).next().is_some() {
            continue;
        }
        let Some(inc) = inc_re.match_at(slice(clean, store_end, part.end), 0) else { continue };
        if macros.contains(group(slice(clean, store_end, part.end), &inc, 1)) {
            continue;
        }
        let tail_end = store_end + inc[1].unwrap();
        let Some(arm) = arm_re.match_at(slice(clean, tail_end, part.end), 0) else { continue };
        let paren = tail_end + arm[1].unwrap() - 1;
        let after = close_paren(clean, paren);
        let switch_head = match after {
            Some(a) if a != 0 => head_re.match_at(slice(clean, a, part.end), 0),
            _ => None,
        };
        let Some(switch_head) = switch_head else { continue };
        let opening = after.unwrap() + switch_head[1].unwrap() - 1;
        let Some(switch_end) = close(clean, opening, '{', '}') else { continue };
        if close_re.match_at(slice(clean, switch_end, part.end), 0).is_none() {
            continue;
        }
        let body = slice(clean, opening + 1, switch_end - 1);
        if decl_re.search(body, 0).is_some() {
            continue;
        }
        let tg: String = escape(&tag).iter().collect();
        let gotos = re(&format!(r"\bgoto\s+{tg}\s*;"));
        if finditer(&gotos, &body_text, 0, body_text.len()).len() != 1 {
            continue;
        }
        let case_re = re(&format!(r"\bcase\s+{NUMBER}\s*:\s*(?:do\s*\{{\s*)?goto\s+{tg}\s*;\s*(?:\}}\s*while\s*\(\s*0\s*\)\s*;)?"));
        let Some(case) = case_re.search(body, 0) else { continue };
        let prefix = slice(body, 0, case[0].unwrap());
        if count(prefix, '{') != count(prefix, '}') {
            continue;
        }
        let case_start = opening + 1 + case[0].unwrap();
        let case_end = opening + 1 + case[1].unwrap();
        let case_text = slice(clean, case_start, case_end);
        let ch = re(&format!(r"\bcase\s+{NUMBER}\s*:")).match_at(case_text, 0).unwrap();
        let mut moved: Text = case_text[..ch[1].unwrap()].to_vec();
        moved.push('\n');
        moved.extend_from_slice(strip(slice(source, start, tail_end)));
        moved.extend(cs("\n break;"));
        let mut jump = cs("goto ");
        jump.extend_from_slice(&tag);
        jump.push(';');
        result.push((FAMILY.to_string(), edit(source, &[(start, tail_end, jump), (case_start, case_end, moved)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_shared_error_label.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
