//! debris.py: changes the permuter's bugs and repair scaffolding left in saved C, taken out again. `clean` is the entry.
//! `clean` answers `ni` (keep the Python) where the Python raises: `int(x, 0)` of a decimal literal with leading zeros
//! (`(int) 010`), an inline helper whose parameter does not end in a name (`int *`), or a temporary whose only two
//! mentions are both in its own assignment (`StopIteration`).
use super::csource::{sl, strip, sub, sub_with};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Raise<T> = Result<T, ()>;

const IDENT: &str = r"[A-Za-z_]\w*";
const INTEGER_CASTS: &str = r"(?:unsigned\s+short|unsigned\s+char|unsigned|short|int|s32|u32|s16|u16|s8|u8|uInt|uLong)";
const PURE: &str = r"(?:[^;{}=()]|\((?:[^;{}=()]|\([^;{}=()]*\))*\)|==|!=|<=|>=)*";
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

/// A pattern from a literal prefix, a name matched as written (the Python concatenates it unescaped) and a suffix.
fn pat(pre: &str, name: &[char], post: &str, flags: u32) -> Regex {
    rx(&[&cs(pre), name, &cs(post)], flags)
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn g(t: &[char], m: &[Option<usize>], n: usize) -> Text {
    t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec()
}

fn has(re: &Regex, t: &[char]) -> bool {
    re.search(t, 0).is_some()
}

fn fullre(s: &str) -> Regex {
    re(&format!(r"(?:{s})\Z"), 0)
}

pub fn close(text: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..text.len() {
        depth += (text[i] == left) as i64 - (text[i] == right) as i64;
        if depth == 0 {
            return Some(i + 1);
        }
    }
    None
}

fn find_from(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

pub fn jumps_out(body: &[char]) -> bool {
    let kw = re(r"\b(for|while|do|switch)\b", 0);
    for m in re(r"\b(break|continue)\b", 0).find_all(body) {
        let nest = &body[..m[0].unwrap()];
        let mut opened = 0;
        for k in kw.find_all(nest) {
            if let Some(brace) = find_from(nest, '{', k[1].unwrap()) {
                if let Some(c) = close(body, brace, '{', '}') {
                    if c > m[0].unwrap() {
                        opened += 1;
                    }
                }
            }
        }
        if opened == 0 {
            return true;
        }
    }
    false
}

fn unwrap_do_zero(mut text: Text) -> Text {
    let declaration = re(r"\s*(?:(?:unsigned|signed|const|volatile|struct|union)\s+)*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:\[[^]]*\])?\s*(?:=[^;]*)?;", 0);
    let tail_re = re(r"\s*while\s*\(\s*0\s*\)\s*;", 0);
    let original = text.clone();
    for m in re(r"\bdo\s*\{", 0).find_all(&original).into_iter().rev() {
        let start = m[0].unwrap();
        let brace = find_from(&text, '{', start).unwrap();
        let end = match close(&text, brace, '{', '}') {
            Some(e) => e,
            None => continue,
        };
        let tail = match tail_re.match_at(&text[end..], 0) {
            Some(t) => t,
            None => continue,
        };
        let body = &text[brace + 1..end - 1];
        if jumps_out(body) {
            continue;
        }
        let inner = strip(body).to_vec();
        let keep = declaration.match_at(&inner, 0).is_some();
        let mut new = text[..start].to_vec();
        if keep {
            new.extend(cs("{ "));
            new.extend(inner);
            new.extend(cs(" }"));
        } else {
            new.extend(inner);
        }
        new.extend_from_slice(&text[end + tail[1].unwrap()..]);
        text = new;
    }
    text
}

fn rows_loops(mut text: Text) -> Text {
    let original = text.clone();
    let head = re(&format!(r"\b({IDENT}):\s*\{{"), 0);
    let if_re = re(r"\s*if\s*\(", 0);
    for m in head.find_all(&original).into_iter().rev() {
        let label = g(&original, &m, 1);
        if !label.starts_with(&cs("__repair_")) {
            continue;
        }
        let goto_all = pat(r"\bgoto\s+", &label, r"\s*;", 0).find_all(&text);
        if goto_all.len() != 1 {
            continue;
        }
        let brace = find_from(&text, '{', m[1].unwrap() - 1).unwrap();
        let end = match close(&text, brace, '{', '}') {
            Some(e) => e,
            None => continue,
        };
        let cond = match if_re.match_at(&text[end..], 0) {
            Some(c) => c,
            None => continue,
        };
        let cond_open = end + cond[1].unwrap() - 1;
        let cond_close = match close(&text, cond_open, '(', ')') {
            Some(c) => c,
            None => continue,
        };
        let jump = match pat(r"\s*goto\s+", &label, r"\s*;", 0).match_at(&text[cond_close..], 0) {
            Some(j) => j,
            None => continue,
        };
        let condition = strip(&text[cond_open + 1..cond_close - 1]).to_vec();
        let body = text[brace + 1..end - 1].to_vec();
        let new = if condition == cs("0") {
            cat(&[&cs("{"), &body, &cs("}")])
        } else if jumps_out(&body) {
            continue;
        } else {
            cat(&[&cs("do {"), &body, &cs("} while ("), &condition, &cs(");")])
        };
        text = cat(&[&text[..m[0].unwrap()], &new, &text[cond_close + jump[1].unwrap()..]]);
    }
    text
}

/// `int(text, 0)` of a literal the patterns allow (`0x..` or decimal digits), saturating; `Err` where Python raises.
fn int0(t: &[char]) -> Raise<u128> {
    let s: String = t.iter().collect();
    let digits = |d: &str, radix: u32| -> u128 {
        let mut v: u128 = 0;
        for c in d.chars() {
            v = v.saturating_mul(radix as u128).saturating_add(c.to_digit(radix).unwrap() as u128);
        }
        v
    };
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return Ok(digits(h, 16));
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    Ok(digits(&s, 10))
}

fn literal_locals(mut text: Text) -> Raise<Text> {
    let mut names: Vec<Text> = re(r"\b(__repair_literal\w*)\b", 0).find_all(&text).iter().map(|m| g(&text, m, 1)).collect();
    names.sort();
    names.dedup();
    for name in names {
        let decl = pat(r"^[ \t]*((?:unsigned\s+)?)int\s+", &name, r"\s*;[ \t]*\n?", MULTILINE).search(&text, 0);
        let sets = pat(r"^[ \t]*", &name, r"\s*=(?!=)\s*(0[xX][0-9a-fA-F]+|\d+)[uU]?\s*;[ \t]*\n?", MULTILINE).find_all(&text);
        let n: String = name.iter().collect();
        let stores = re(&format!(r"(?<![\w.]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)"), 0).find_all(&text);
        let decl = match decl {
            Some(d) if sets.len() == 1 && stores.len() == 1 => d,
            _ => continue,
        };
        let unsigned = decl[2].unwrap() != decl[3].unwrap();
        let value = g(&text, &sets[0], 1);
        let mut literal = value.clone();
        if unsigned {
            literal.push('U');
        }
        if int0(&value)? >= 1u128 << 31 && !unsigned {
            continue;
        }
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        let (ss, se) = (sets[0][0].unwrap(), sets[0][1].unwrap());
        let uses: Vec<(usize, usize)> = pat(r"(?<![\w.])", &name, r"\b", 0)
            .find_all(&text)
            .iter()
            .map(|u| (u[0].unwrap(), u[1].unwrap()))
            .filter(|&(a, _)| !((ds <= a && a < de) || (ss <= a && a < se)))
            .collect();
        if uses.iter().any(|&(a, _)| a < ss) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = uses.iter().map(|&(a, b)| (a, b, literal.clone())).collect();
        edits.push((ss, se, vec![]));
        edits.push((ds, de, vec![]));
        edits.sort_by(|x, y| (y.0, y.1, &y.2).cmp(&(x.0, x.1, &x.2)));
        for (a, b, new) in edits {
            text = cat(&[sl(&text, 0, a), &new, sl(&text, b, text.len())]);
        }
    }
    Ok(text)
}

fn calls(text: &[char]) -> Vec<Text> {
    re(&format!(r"\b({IDENT})\s*\("), 0)
        .find_all(text)
        .iter()
        .map(|m| g(text, m, 1))
        .filter(|c| {
            let s: String = c.iter().collect();
            !KEYWORDS.contains(&s.as_str()) && s != "M2C_FIELD"
        })
        .collect()
}

fn pure(expr: &[char]) -> bool {
    calls(expr).is_empty() && !has(&re(r"(?<![=!<>])=(?!=)|\+\+|--", 0), expr)
}

fn words(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn single_use_temporaries(mut text: Text) -> Raise<Text> {
    let mut names: Vec<Text> = re(r"\b(__repair_(?:addr|value|result|var|cached|hoisted|operand)\w*)\b", 0)
        .find_all(&text)
        .iter()
        .map(|m| g(&text, m, 1))
        .collect();
    names.sort();
    names.dedup();
    let pure_re = PURE;
    for name in names {
        let n: String = name.iter().collect();
        let decl = match pat(r"^[ \t]*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*[\s*]*?)\s*\b", &name, r"\s*;[ \t]*\n?", MULTILINE).search(&text, 0) {
            Some(d) => d,
            None => continue,
        };
        let kind: Text = words(&g(&text, &decl, 1)).join(&' ');
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        let mentions: Vec<(usize, usize)> = pat(r"(?<![\w.])", &name, r"\b", 0)
            .find_all(&text)
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(a, _)| !(ds <= a && a < de))
            .collect();
        let inline = re(&format!(r"\(\s*{n}\s*=(?!=)\s*({pure_re})\)"), 0).search(&text, 0);
        if let Some(inl) = &inline {
            let expr = g(&text, inl, 1);
            if mentions.len() == 1 && pure(&expr) {
                let (is, ie) = (inl[0].unwrap(), inl[1].unwrap());
                let mut t = cat(&[&text[..is], &cs("(("), &kind, &cs(")("), strip(&expr), &cs("))"), &text[ie..]]);
                if de <= is {
                    t = cat(&[&t[..ds], &t[de..]]);
                }
                text = t;
                continue;
            }
        }
        let stmt = match pat(r"^[ \t]*", &name, r"\s*=(?!=)\s*([^;]*);[ \t]*\n?", MULTILINE).search(&text, 0) {
            Some(s) => s,
            None => continue,
        };
        let rhs = g(&text, &stmt, 1);
        if mentions.len() != 2 || !pure(&rhs) {
            continue;
        }
        let (ss, se) = (stmt[0].unwrap(), stmt[1].unwrap());
        let (us, ue) = match mentions.iter().find(|&&(a, _)| !(ss <= a && a < se)) {
            Some(&u) => u,
            None => return Err(()),
        };
        let between: Text = sl(&text, se, us).to_vec();
        let mut idents: Vec<Text> = re(IDENT, 0).find_all(&rhs).iter().map(|m| g(&rhs, m, 0)).collect();
        idents.sort();
        idents.dedup();
        let loads = has(&re(r"\*|->|\[|M2C_FIELD", 0), &rhs);
        if us < se || has(&re(&format!(r"\b(goto|return|case|default)\b|{IDENT}\s*:(?!:)|[{{}}]"), 0), &between) {
            continue;
        }
        let writes = |n: &Text| {
            let ns: String = n.iter().collect();
            has(&re(&format!(r"(?<![\w.>]){ns}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{ns}\b|\b{ns}\s*(?:\+\+|--)"), 0), &between)
        };
        if idents.iter().any(writes) {
            continue;
        }
        if loads && (has(&re(r"(?<![=!<>])=(?!=)|\+\+|--", 0), &between) || !calls(&between).is_empty()) {
            continue;
        }
        let new = cat(&[&cs("(("), &kind, &cs(")("), strip(&rhs), &cs("))")]);
        text = cat(&[&text[..us], &new, &text[ue..]]);
        text = cat(&[&text[..ss], &text[se..]]);
        if ds < ss {
            text = cat(&[&text[..ds], &text[de..]]);
        }
    }
    Ok(text)
}

fn phase_union(text: Text) -> Text {
    let decl = match re(r"^[ \t]*union\s*\{\s*void\s*\*\s*pointer\s*;\s*s32\s+value\s*;\s*\}\s*(__repair_phase_storage\w*)\s*;", MULTILINE).search(&text, 0) {
        Some(d) => d,
        None => return text,
    };
    let name = g(&text, &decl, 1);
    let n: String = name.iter().collect();
    let local: Text = cs(&n.replace("_storage", "_pointer"));
    let whole = text[decl[0].unwrap()..decl[1].unwrap()].to_vec();
    let a = sub_with(&pat(r"\b", &name, r"\.value\s*=(?!=)\s*([^;]+);", 0), &text, |t, m| cat(&[&local, &cs(" = (void *)("), strip(&t[m[2].unwrap()..m[3].unwrap()]), &cs(");")]));
    let b = sub(&pat(r"\b", &name, r"\.value\b", 0), &a, &cat(&[&cs("((s32) "), &local, &cs(")")]));
    let c = sub(&pat(r"\b", &name, r"\.pointer\b", 0), &b, &local);
    // `text.replace(whole, head + 'void *local;', 1)`
    let head = &whole[..whole.windows(5).position(|w| *w == cs("union")[..]).unwrap()];
    let replacement = cat(&[head, &cs("void *"), &local, &cs(";")]);
    match (0..c.len()).find(|&i| c[i..].starts_with(&whole)) {
        Some(i) => cat(&[&c[..i], &replacement, &c[i + whole.len()..]]),
        None => c,
    }
}

fn value_blocks(text: Text) -> Text {
    let block = re(
        &format!(r"\{{\s*(?P<type>{IDENT})\s+(?P<name>__repair_value\w*)\s*;\s*(?P=name)\s*=(?!=)\s*(?P<expr>[^;{{}}]*);\s*(?P<target>{IDENT})\s*=(?!=)\s*(?P=name)\s*;\s*\}}"),
        0,
    );
    let original = text.clone();
    sub_with(&block, &original, |t, m| {
        let (ty, expr, target) = (g(t, m, 1), g(t, m, 3), g(t, m, 4));
        let decl_re = rx(&[&cs(r"^[ \t]*"), &ty, &cs(r"\s+"), &target, &cs(r"\s*;")], MULTILINE);
        if has(&decl_re, &original) {
            cat(&[&target, &cs(" = "), strip(&expr), &cs(";")])
        } else {
            t[m[0].unwrap()..m[1].unwrap()].to_vec()
        }
    })
}

fn inline_helpers(text: Text) -> Raise<Text> {
    let helper = re(
        &format!(r"^static\s+__inline__\s+{IDENT}\s+(?P<name>__repair_inline\w*)\s*\((?P<params>[^)]*)\)\s*\{{\s*return\s+(?P<body>[^;{{}}]*);\s*\}}[ \t]*\n"),
        MULTILINE,
    );
    let last_name = re(r"([A-Za-z_]\w*)\s*$", 0);
    let simple = fullre(r"[A-Za-z_]\w*|-?\d+|0[xX][0-9a-fA-F]+");
    for m in helper.find_all(&text) {
        let (name, body0) = (g(&text, &m, 1), g(&text, &m, 3));
        let mut params: Vec<Text> = vec![];
        for p in g(&text, &m, 2).split(|&c| c == ',') {
            if strip(p).is_empty() {
                continue;
            }
            let l = last_name.search(p, 0).ok_or(())?;
            params.push(g(p, &l, 1));
        }
        let rest0 = text[m[1].unwrap()..].to_vec();
        let calls = pat(r"\b", &name, r"\s*\(([^()]*)\)", 0).find_all(&rest0);
        let args: Vec<Vec<Text>> = calls.iter().map(|c| g(&rest0, c, 1).split(|&ch| ch == ',').map(|a| strip(a).to_vec()).collect()).collect();
        if calls.is_empty() || args.iter().any(|a| a.len() != params.len() || !a.iter().all(|x| simple.match_at(x, 0).is_some())) {
            continue;
        }
        let mut rest = rest0.clone();
        for (c, a) in calls.iter().zip(args.iter()).rev() {
            let mut body = body0.clone();
            for (p, x) in params.iter().zip(a.iter()) {
                body = sub(&pat(r"\b", p, r"\b", 0), &body, x);
            }
            rest = cat(&[&rest[..c[0].unwrap()], &cs("("), &body, &cs(")"), &rest[c[1].unwrap()..]]);
        }
        return inline_helpers(cat(&[&text[..m[0].unwrap()], &rest]));
    }
    Ok(text)
}

fn cached_pointers(mut text: Text) -> Text {
    let cached = re(&format!(r"^(?:static\s+)?void\s*\*\s*(?P<name>__repair_cached\w*)\s*=\s*(?P<symbol>{IDENT})\s*;[ \t]*\n"), MULTILINE);
    let original = text.clone();
    for m in cached.find_all(&original) {
        let (name, symbol) = (g(&original, &m, 1), g(&original, &m, 2));
        let tail = sl(&text, m[1].unwrap(), text.len()).to_vec();
        let rest = sub(&pat(r"\b", &name, r"\b", 0), &tail, &symbol);
        if pat(r"\b", &symbol, r"\s*=(?!=)", 0).search(&tail, 0).is_none() {
            text = cat(&[sl(&text, 0, m[0].unwrap()), &rest]);
        }
    }
    text
}

fn scaffolding(mut text: Text, unwrap: bool) -> Raise<Text> {
    text = sub(&re(r"/\*\s*__repair_\w*\s*\*/", 0), &text, &[]);
    text = rows_loops(text);
    if unwrap {
        text = unwrap_do_zero(text);
    }
    text = literal_locals(text)?;
    text = single_use_temporaries(text)?;
    text = phase_union(text);
    text = value_blocks(text);
    text = inline_helpers(text)?;
    Ok(cached_pointers(text))
}

fn read_before_set(text: Text) -> Text {
    let statement = re(&format!(r"^(?P<indent>[ \t]*)(?P<lhs>{IDENT})\s*=(?!=)(?P<rhs>[^;{{}}]*);[ \t]*\n"), MULTILINE);
    let heads_re = re(r"^\S[^\n]*\{[ \t]*$", MULTILINE);
    let addr = re(r"(?&)\s*[A-Za-z_]", 0);
    for first in statement.find_all(&text) {
        let second = match statement.match_at(&text, first[1].unwrap()) {
            Some(s) => s,
            None => continue,
        };
        if g(&text, &second, 1) != g(&text, &first, 1) {
            continue;
        }
        let var = g(&text, &second, 2);
        let fs = first[0].unwrap();
        if var == g(&text, &first, 2) || pat(r"(?<![\w.>])", &var, r"\b", 0).search(&g(&text, &first, 3), 0).is_none() {
            continue;
        }
        let before_text = &text[..fs];
        let body = heads_re.find_all(before_text).last().map_or(0, |h| h[1].unwrap());
        let before = pat(r"(?<![\w.>])", &var, r"\b", 0).find_all(before_text);
        if before.len() != 1 || before[0][0].unwrap() < body || has(&addr, &text[body..fs]) {
            continue;
        }
        let b0 = before[0][0].unwrap();
        let ls = (0..b0).rev().find(|&i| text[i] == '\n').map_or(0, |i| i + 1);
        let le = find_from(&text, '\n', b0).map_or(text.len() - 1, |i| i);
        let line = sl(&text, ls, le);
        let line_re = rx(&[&cs(r"(?:[ \t]*[A-Za-z_][\w ]*?[\s*]+"), &var, &cs(r"\s*;[ \t]*)\Z")], 0);
        if line_re.match_at(line, 0).is_none() {
            continue;
        }
        return cat(&[&text[..fs], &text[second[0].unwrap()..second[1].unwrap()], &text[fs..first[1].unwrap()], &text[second[1].unwrap()..]]);
    }
    text
}

/// `clean(source, unwrap_do_zero=True)`: the C without the debris, or `None` when nothing came out; the outer `None`
/// is a Python exception (the caller keeps the Python).
pub fn clean(source: &[char], unwrap: bool) -> Option<Option<Text>> {
    if source.is_empty() {
        return Some(None);
    }
    let mut text = sub_with(
        &re(&format!(r"(\*\s*\)\s*\(\s*)\(\s*{INTEGER_CASTS}\s*\)\s*({IDENT})\s*\)"), 0),
        source,
        |t, m| cat(&[&g(t, m, 1), &g(t, m, 2), &cs(")")]),
    );
    text = sub_with(
        &re(&format!(r"\(\s*{INTEGER_CASTS}\s*\)\s*(char|short|int|long|void|float|double|s8|u8|s16|u16|s32|u32|f32)(\s*\*)"), 0),
        &text,
        |t, m| cat(&[&g(t, m, 1), &g(t, m, 2)]),
    );
    text = sub(&re(r"(?<![\w.])register\s+(?=[A-Za-z_]\w*\s*=(?!=))", 0), &text, &[]);
    text = read_before_set(text);
    text = sub_with(
        &re(&format!(r"(?P<q>{IDENT})\s*=\s*\(\s*char\s*\*\s*\)\s*\((?P<b>[^;()]*)\)\s*;\s*(?P=q)\s*\+=\s*\(\s*s32\s*\)\s*\((?P<k>[^;()]*)\)\s*;"), 0),
        &text,
        |t, m| cat(&[&g(t, m, 1), &cs(" = (char *)("), &g(t, m, 2), &cs(") + "), &g(t, m, 3), &cs(";")]),
    );
    text = sub(&re(r"\(\s*(?:unsigned\s+short|short)\s*\)\s*(?=[A-Za-z_]\w*\s*(?:[|&^+\-*/%]|<<|>>)(?!=))", 0), &text, &[]);
    text = sub(&re(r"\(\s*(?:unsigned\s+short|short)\s*\)\s*(?=[A-Za-z_]\w*\s*(?:[!=]=|<=|>=|<(?!<)|>(?!>)))", 0), &text, &[]);
    // INT_LITERAL: `int(m[1], 0)` raises for a decimal with leading zeros
    let mut failed = false;
    text = sub_with(&re(r"\(\s*int\s*\)\s*(0[xX][0-9a-fA-F]+|\d+)\b(?![uUlL.])", 0), &text, |t, m| {
        let lit = g(t, m, 1);
        match int0(&lit) {
            Ok(v) if v <= 0x7FFFFFFF => lit,
            Ok(_) => t[m[0].unwrap()..m[1].unwrap()].to_vec(),
            Err(()) => {
                failed = true;
                vec![]
            }
        }
    });
    if failed {
        return None;
    }
    text = sub_with(&re(r"\(\s*(unsigned\s+short|unsigned\s+char|short|s16|u16|s8|u8)\s*\)\s*(0[xX][0-9a-fA-F]+)[uU]?\b", 0), &text, |t, m| {
        let ty: String = words(&g(t, m, 1)).join(&' ').iter().collect();
        let width: u128 = match ty.as_str() {
            "unsigned short" | "short" | "s16" | "u16" => 0xFFFF,
            _ => 0xFF,
        };
        let lit = g(t, m, 2);
        if int0(&lit).unwrap() <= width {
            t[m[0].unwrap()..m[1].unwrap()].to_vec()
        } else {
            lit
        }
    });
    text = scaffolding(text, unwrap).ok()?;
    Some(if text != source { Some(text) } else { None })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "debris.clean" => {
            if a[0] == "none" {
                return Some("none".into());
            }
            let unwrap = if a.len() > 1 { boolean(a[1]) } else { true };
            Some(match clean(&text(a[0]), unwrap) {
                None => "ni".into(),
                Some(r) => opt(r, |t| s(&t)),
            })
        }
        _ => None,
    }
}
