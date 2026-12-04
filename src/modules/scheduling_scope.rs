//! scheduling_scope.py: split a function's last straight-line run in two with a `do { } while (0)`.
//! Public Python-named functions: `variants(source, name, arch='mips', asm='', header='')`. `None` ("ni") where Python
//! raises (`rindex`/`index` on text without the character).
use super::csource::{blank, find, strip, sub};
use super::goto_structure_repairs::Arena;
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use super::wave24a_util::{esc, fullmatch};
use crate::scan::{py_isspace, statements_scheduling};

type Text = Vec<char>;
type Cand = (Text, Text);

const FAMILY: &str = "scheduling_scope";
const LIMIT: usize = 64;
const MIN_WRAPPED: usize = 2;
const ID: &str = r"[A-Za-z_]\w*";

fn cs(s: &str) -> Text {
    s.chars().collect()
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn compound() -> crate::pyre::Regex {
    re(&format!(r"^\s*(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|asm|__asm__)\b|^\s*\{{|^\s*\w+\s*:(?!:)"))
}

fn fresh(source: &[char], stem: &str) -> String {
    let mut n = 1;
    while re(&format!(r"\b{stem}_{n}\b")).search(source, 0).is_some() {
        n += 1;
    }
    format!("{stem}_{n}")
}

fn declared_type(source: &[char], upto: usize, symbol: &[char]) -> Option<Text> {
    let head = &source[..upto.min(source.len())];
    let hit = re_m(&format!(r"^\s*extern\s+((?:(?:const|volatile|unsigned|signed|struct)\s+)*{ID}(?:\s*\*)*)\s*{}\s*;", esc(symbol))).search(head, 0)?;
    let g = group(head, &hit, 1);
    if g.windows(8).any(|w| w == cs("volatile").as_slice()) {
        return None;
    }
    let collapsed = sub(&re(r"\s+"), g, &cs(" "));
    Some(strip(&collapsed).to_vec())
}

fn indent(source: &[char], start: usize) -> Text {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let l = &source[line..start];
    if strip(l).is_empty() { l.to_vec() } else { vec![] }
}

fn narrow_store_scopes(source: &[char], clean: &[char], opening: usize, closing: usize) -> Vec<Cand> {
    let mut a = Arena::empty();
    let Ok(root) = a.parse(clean, opening + 1, closing) else { return vec![] };
    let store = re(&format!(
        r"\*\s*\(+\s*\(\s*(s16|u16|s8|u8)\s*\*\s*\)\s*\(+\s*\(char\s*\*\s*\)\s*({ID})\s*\)*\s*\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)+\s*=(?!=)"
    ));
    let mut blocks = vec![];
    a.blocks(root, &mut blocks);
    let mut result = vec![];
    for list in blocks {
        let stmts = &a.lists[list];
        if stmts.len() < 3 {
            continue;
        }
        for w in stmts.windows(3) {
            if w.iter().any(|&x| a.sts[x].kind != "simple") {
                continue;
            }
            let texts: Vec<&[char]> = w.iter().map(|&x| &clean[a.sts[x].start..a.sts[x].end]).collect();
            let ms: Vec<Option<Vec<Option<usize>>>> = texts.iter().map(|t| store.match_at(t, 0)).collect();
            if ms.iter().any(|m| m.is_none()) {
                continue;
            }
            let g = |i: usize, k: usize| group(texts[i], ms[i].as_ref().unwrap(), k);
            let t1 = s(g(1, 1));
            let t2 = s(g(2, 1));
            if !(t1 == "s16" || t1 == "u16") || !(t2 == "s8" || t2 == "u8") || !(g(0, 2) == g(1, 2) && g(1, 2) == g(2, 2)) {
                continue;
            }
            let offs = [g(0, 3), g(1, 3), g(2, 3)];
            if offs[0] == offs[1] || offs[1] == offs[2] || offs[0] == offs[2] {
                continue;
            }
            let middle = &a.sts[w[1]];
            let mut t = source[..middle.start].to_vec();
            t.extend(cs("do { "));
            t.extend_from_slice(&source[middle.start..middle.end]);
            t.extend(cs(" } while (0);"));
            t.extend_from_slice(&source[middle.end..]);
            result.push((cs(FAMILY), t));
            if result.len() == 8 {
                return result;
            }
        }
    }
    result
}

fn wrap(indent: &[char], body: &[char]) -> Text {
    let mut t = cs("do {\n");
    t.extend_from_slice(indent);
    t.extend(cs("    "));
    t.extend(sub(&re(r"\n(?=[ \t]*\S)"), body, &cs("\n    ")));
    t.push('\n');
    t.extend_from_slice(indent);
    t.extend(cs("} while (0);"));
    t
}

fn variants_r(source: &[char], name: &[char], arch: &[char]) -> Option<Vec<Cand>> {
    if arch != cs("mips").as_slice() {
        return Some(vec![]);
    }
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let closing = clean[..sp.1.min(clean.len())].iter().rposition(|&c| c == '}');
    let (Some(opening), Some(closing)) = (opening, closing) else { return Some(vec![]) };
    if closing < opening || re_m(r"^\s*#").search(slice(&clean, sp.0, sp.1), 0).is_some() {
        return Some(vec![]);
    }
    let comparison = re_m(&format!(r"(?:^|[;{{}}])\s*({ID}\s*=\s*(?:\({ID}\)\s*)?\(\s*{ID}\s*(?:<=|>=|<|>|==|!=)\s*{ID}\s*\)\s*;)"));
    let mut out: Vec<Cand> = vec![];
    for m in finditer(&comparison, &clean, opening + 1, closing) {
        let (a, b) = span(&m, 1);
        let mut t = source[..a].to_vec();
        t.extend(cs("do { "));
        t.extend_from_slice(&source[a..b]);
        t.extend(cs(" } while (0);"));
        t.extend_from_slice(&source[b..]);
        out.push((cs(FAMILY), t));
    }
    out.truncate(LIMIT);
    out.extend(narrow_store_scopes(source, &clean, opening, closing));
    out.truncate(LIMIT);
    if re(r"\bvolatile\b").search(slice(&clean, sp.0, sp.1), 0).is_some() {
        return Some(out);
    }
    let statements = statements_scheduling(&clean, opening as isize + 1, closing as isize)?;
    if statements.len() < MIN_WRAPPED + 1 {
        return Some(out);
    }
    let text: Vec<&[char]> = statements.iter().map(|&(a, b)| &clean[a..b]).collect();
    let call_re = re(&format!(r"\b{ID}\s*\("));
    let decl_re = re(&format!(r"^\s*(?:(?:const|volatile|unsigned|signed|struct|register|static)\s+)*{ID}(?:\s+|\s*\*+\s*){ID}\s*(?:=|;|\[)"));
    let comp = compound();
    let mut last = statements.len();
    let tl = text[text.len() - 1];
    if call_re.search(tl, 0).is_some() && comp.match_at(tl, 0).is_none() && decl_re.match_at(tl, 0).is_none() {
        last -= 1;
    }
    let mut first = last;
    while first > 0 && comp.match_at(text[first - 1], 0).is_none() && call_re.search(text[first - 1], 0).is_none() && decl_re.match_at(text[first - 1], 0).is_none() {
        first -= 1;
    }
    let end = statements.len();
    let call: &[char] = if last < end { text[end - 1] } else { &[] };
    let mut symbols: Vec<Text> = vec![];
    if !call.is_empty() {
        let open = call.iter().position(|&c| c == '(')?;
        let rpar = call.iter().rposition(|&c| c == ')')?;
        let args = if open + 1 <= rpar { &call[open + 1..rpar] } else { &call[0..0] };
        for arg in args.split(|&c| c == ',') {
            let arg = strip(arg);
            if fullmatch(ID, arg).is_some() && !symbols.iter().any(|x| x == arg) && declared_type(source, sp.0, arg).map_or(false, |t| !t.is_empty()) {
                symbols.push(arg.to_vec());
            }
        }
    }
    for k in first..end {
        if end - k < MIN_WRAPPED {
            break;
        }
        let (a, b) = (statements[k].0, statements[end - 1].1);
        let ind = indent(source, a);
        let wrapped = wrap(&ind, &source[a..b]);
        let mut t = source[..a].to_vec();
        t.extend(wrapped);
        t.extend_from_slice(&source[b..]);
        out.push((cs(FAMILY), t));
        for symbol in &symbols {
            for h in first..=k {
                let temp = cs(&fresh(source, "repair_scope"));
                let kind = declared_type(source, sp.0, symbol)?;
                let call_a = statements[end - 1].0;
                let pat = re(&format!(r"(?<![\w.>]){}(?![\w(])", esc(symbol)));
                let new_call = sub(&pat, &source[call_a..b], &temp);
                let mut new_body = source[a..call_a].to_vec();
                new_body.extend(new_call);
                let wrapped = wrap(&ind, &new_body);
                let hoist_at = statements[h].0;
                let mut hoist = temp.clone();
                hoist.extend(cs(" = "));
                hoist.extend_from_slice(symbol);
                hoist.extend(cs(";\n"));
                hoist.extend(indent(source, hoist_at));
                let mut src = source[..hoist_at].to_vec();
                src.extend_from_slice(&hoist);
                if h != k {
                    src.extend_from_slice(&source[hoist_at..a]);
                }
                src.extend(wrapped);
                src.extend_from_slice(&source[b..]);
                let nf = find(&src, name)?.0;
                let at = (nf..=src.len().checked_sub(name.len())?).find(|&i| src[i..i + name.len()] == *name)?;
                let body_open = (at..src.len()).find(|&i| src[i] == '{')?;
                let mut fin = src[..body_open + 1].to_vec();
                fin.extend(cs(&format!("\n    {} {};", s(&kind), s(&temp))));
                fin.extend_from_slice(slice_from(&src, body_open + 1));
                out.push((cs(FAMILY), fin));
            }
        }
    }
    let mut unique: Vec<Cand> = vec![];
    for item in out {
        if item.1 != source && !unique.iter().any(|u| u.1 == item.1) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    Some(unique)
}

/// `variants(...)`; `None`: Python raises.
pub fn variants(source: &[char], name: &[char], arch: &[char], _asm: &[char], _header: &[char]) -> Option<Vec<Cand>> {
    variants_r(source, name, arch)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scheduling_scope.variants" => {
            if a.len() != 5 || a.iter().enumerate().any(|(i, x)| *x == "none" && i != 2) {
                return Some("ni".into());
            }
            if a[2] == "none" {
                // `None != 'mips'`: no proposals
                return Some("[]".into());
            }
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
                None => Some("ni".into()),
            }
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() -> bool {
    py_isspace(' ')
}
