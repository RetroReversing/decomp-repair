//! narrow_bool_shapes.py: the narrow-parameter unwrap and the boolean-pair inline (and both at once).
//! Complete for every argument; the typed `_scan.top_pieces` kernel and the Python loop agree, so one loop is used.
use super::csource::sub_with;
use super::integer_repair_support::{decl_regex, edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, rfind_ch, rstrip, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY_PARAM: &str = "narrow_param_unwrap";
const FAMILY_BOOL: &str = "bool_pair_inline";
const FAMILY_BOTH: &str = "narrow_bool_shapes";
const NARROW: [&str; 9] = ["u8", "u16", "s8", "s16", "unsigned char", "unsigned short", "signed char", "short", "char"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn narrow(kind: &[char]) -> bool {
    NARROW.iter().any(|n| cs(n) == kind)
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

/// `_split(text)`: top-level comma-separated pieces, stripped.
fn split(text: &[char]) -> Vec<Text> {
    let (mut pieces, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (i, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            pieces.push(strip(&text[start..i]).to_vec());
            start = i + 1;
        }
    }
    pieces.push(strip(&text[start..]).to_vec());
    pieces
}

/// `_params(text)`: `(type, name)` of each parameter, or `None` when one is not `type name`.
fn params(text: &[char]) -> Option<Vec<(Text, Text)>> {
    let pat = full(&format!(r"((?:unsigned\s+|signed\s+)?{IDENT}(?:\s*\*+)?)(?:\s+|(?<=\*)\s*)({IDENT})"));
    let ws = re(r"\s+");
    let mut out = vec![];
    for piece in split(text) {
        let m = pat.match_at(&piece, 0)?;
        out.push((strip(&sub(&ws, &[' '], grp(&piece, &m, 1).unwrap(), 0)).to_vec(), grp(&piece, &m, 2).unwrap().to_vec()));
    }
    Some(out)
}

fn lookup<'a>(table: &'a [(Text, Text)], key: &[char]) -> Option<&'a Text> {
    table.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn unwrap(source: &[char], part: &View) -> Option<Vec<Edit>> {
    let helper = re(&format!(
        r"(?:static\s+inline|inline\s+static)\s+([\w\s]*?\w[\w\s]*?\s*\**)\s*\b({IDENT})\s*\(([^()]*)\)\s*{{\s*return\s+([^;{{}}]+);\s*}}"
    ));
    let mut helpers: Vec<(Text, (Vec<(Text, Text)>, Text))> = vec![];
    let head = &part.clean[..part.opening];
    for m in helper.find_all(head) {
        let (hname, hparams, expr) = (grp(head, &m, 2).unwrap(), grp(head, &m, 3).unwrap(), grp(head, &m, 4).unwrap());
        let Some(ps) = params(hparams) else { continue };
        if ps.is_empty() || !ps.iter().any(|(k, _)| narrow(k)) || re(&format!(r"\b{}\b", esc(hname))).search(expr, 0).is_some() {
            continue;
        }
        let entry = (ps, strip(expr).to_vec());
        match helpers.iter_mut().find(|(k, _)| k == hname) {
            Some(slot) => slot.1 = entry,
            None => helpers.push((hname.to_vec(), entry)),
        }
    }
    if helpers.is_empty() {
        return None;
    }
    let mut edits: Vec<Edit> = vec![];
    let mut declarations: Vec<Text> = vec![];
    let mut taken: Vec<Text> = vec![];
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*\(([^;{{}}]*)\)\s*;"));
    let fullarg = full(r"[\w.]+|\([^()]*\)|sizeof\s*\([^()]*\)");
    let ident_sub = re(&format!(r"(?<![\w.>])({IDENT})\b"));
    let indent_re = re(r"[ \t]*");
    for found in finditer(&call, &part.clean, part.opening, part.end) {
        let callee = grp(&part.clean, &found, 2).unwrap();
        let Some((_, (ps, expression))) = helpers.iter().find(|(k, _)| k == callee) else { continue };
        let fs = found[0].unwrap();
        let last = rstrip(&part.clean[..fs]).last().copied();
        if !matches!(last, Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let args = split(&source[found[6].unwrap()..found[7].unwrap()]);
        if args.len() != ps.len() {
            continue;
        }
        let mut replacement: Vec<(Text, Text)> = vec![];
        let mut temps: Vec<Text> = vec![];
        for ((kind, pname), argument) in ps.iter().zip(args.iter()) {
            if narrow(kind) {
                let mut temp = callee.to_vec();
                temp.push('_');
                temp.extend_from_slice(pname);
                while taken.contains(&temp) || re(&format!(r"\b{}\b", esc(&temp))).search(source, 0).is_some() {
                    temp.push('_');
                }
                taken.push(temp.clone());
                let mut line = temp.clone();
                line.extend(cs(" = "));
                line.extend_from_slice(argument);
                line.push(';');
                temps.push(line);
                let mut decl = cs("  ");
                decl.extend_from_slice(kind);
                decl.push(' ');
                decl.extend_from_slice(&temp);
                decl.push(';');
                declarations.push(decl);
                replacement.push((pname.clone(), temp));
            } else {
                let value = if fullarg.match_at(argument, 0).is_some() {
                    argument.clone()
                } else {
                    let mut t = cs("(");
                    t.extend_from_slice(argument);
                    t.push(')');
                    t
                };
                replacement.push((pname.clone(), value));
            }
        }
        let body = sub_with(&ident_sub, expression, |t, m| {
            let word = &t[m[2].unwrap()..m[3].unwrap()];
            lookup(&replacement, word).cloned().unwrap_or_else(|| t[m[0].unwrap()..m[1].unwrap()].to_vec())
        });
        let line_start = rfind_ch(source, '\n', 0, fs).map_or(0, |p| p + 1);
        let im = indent_re.match_at(slice_from(source, line_start), 0).unwrap();
        let mut sep = cs("\n");
        sep.extend_from_slice(&source[line_start..line_start + im[1].unwrap()]);
        let mut last_stmt = grp(&part.clean, &found, 1).unwrap().to_vec();
        last_stmt.extend(cs(" = "));
        last_stmt.extend(body);
        last_stmt.push(';');
        temps.push(last_stmt);
        let mut text: Text = vec![];
        for (k, t) in temps.iter().enumerate() {
            if k > 0 {
                text.extend_from_slice(&sep);
            }
            text.extend_from_slice(t);
        }
        edits.push((fs, found[1].unwrap(), text));
    }
    if edits.is_empty() {
        return None;
    }
    let opening = part.opening + 1;
    let hay = &part.clean[..part.end.min(part.clean.len())];
    let declared = decl_regex().search_from(hay, part.opening, false);
    let where_ = declared.as_ref().map_or(opening, |d| d[0].unwrap());
    let line = if declared.is_some() { rfind_ch(source, '\n', 0, where_).map_or(0, |p| p + 1) } else { opening };
    let mut text: Text = if declared.is_some() { vec![] } else { cs("\n") };
    for (k, d) in declarations.iter().enumerate() {
        if k > 0 {
            text.push('\n');
        }
        text.extend_from_slice(d);
    }
    text.push('\n');
    edits.push((line, line, text));
    Some(edits)
}

fn bool_pairs(part: &View) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let pattern = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}]*?[=!<>]=[^;{{}}=]*?);\s*({IDENT})\s*=(?!=)\s*([^;{{}}]*?[=!<>]=[^;{{}}=]*?);\s*if\s*\("
    ));
    let impure = re(&format!(r"(?<![\w.>])(?!sizeof\b){IDENT}\s*\(|\+\+|--|(?<![=!<>])=(?!=)"));
    let casts = re(r"\(\s*(?:u16|u8|u32|s32|int)\s*\)");
    let ident = re(IDENT);
    let shape = full(&format!(r"[\s()]*{IDENT}[\s()]*&[\s()]*{IDENT}[\s()]*"));
    let integer_before = re(&format!(r"\b(?:{INTEGER})\s+$"));
    let mut orders: [Vec<Edit>; 2] = [vec![], vec![]];
    for found in finditer(&pattern, clean, part.opening, part.end) {
        let (x, ex, y, ey) = (grp(clean, &found, 1).unwrap(), grp(clean, &found, 2).unwrap(), grp(clean, &found, 3).unwrap(), grp(clean, &found, 4).unwrap());
        let (fstart, fend) = (found[0].unwrap(), found[1].unwrap());
        if x == y || re(&format!(r"(?<![\w.>]){}\b", esc(x))).search(ey, 0).is_some() {
            continue;
        }
        if impure.search(ex, 0).is_some() || impure.search(ey, 0).is_some() {
            continue;
        }
        let (mut depth, mut close) = (1i64, fend);
        while close < part.end && depth != 0 {
            depth += match clean[close] { '(' => 1, ')' => -1, _ => 0 };
            close += 1;
        }
        if depth != 0 {
            continue;
        }
        let test = sub(&casts, &[], &clean[fend..close - 1], 0);
        let mut names: Vec<Text> = ident.find_all(&test).iter().map(|m| test[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let mut want = vec![x.to_vec(), y.to_vec()];
        names.sort();
        want.sort();
        let has = |p: &str| test.windows(2).any(|w| st(w) == p);
        if names != want || has("&&") || has("||") || shape.match_at(&test, 0).is_none() {
            continue;
        }
        let mut broke = false;
        for name in [x, y] {
            let word = re(&format!(r"(?<![\w.>]){}\b", esc(name)));
            let rest = word.find_all(&clean[close..part.end]);
            let before: Vec<_> = word
                .find_all(&clean[part.opening..fstart])
                .into_iter()
                .filter(|m| integer_before.search(&clean[..part.opening + m[0].unwrap()], 0).is_none())
                .collect();
            let assigns = re(&format!(r"{}\s*=(?!=)", esc(name)));
            if let Some(r) = rest.first() {
                if assigns.match_at(slice_from(clean, close + r[0].unwrap()), 0).is_none() {
                    broke = true;
                    break;
                }
            }
            if let Some(b) = before.first() {
                if assigns.match_at(slice_from(clean, part.opening + b[0].unwrap()), 0).is_none() {
                    broke = true;
                    break;
                }
            }
        }
        if broke {
            continue;
        }
        let (first, second) = (strip(ex).to_vec(), strip(ey).to_vec());
        for (index, (one, two)) in [(&first, &second), (&second, &first)].into_iter().enumerate() {
            let mut t = cs("if ((");
            t.extend_from_slice(one);
            t.extend(cs(") & ("));
            t.extend_from_slice(two);
            t.extend(cs("))"));
            orders[index].push((fstart, close, t));
        }
    }
    orders.into_iter().filter(|e| !e.is_empty()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut result = vec![];
    let unwrapped = unwrap(source, &part);
    if let Some(u) = &unwrapped {
        let text = edit(source, u);
        if text != source {
            result.push((FAMILY_PARAM.to_string(), text));
        }
    }
    let pairs = bool_pairs(&part);
    for edits in &pairs {
        let text = edit(source, edits);
        if text != source {
            result.push((FAMILY_BOOL.to_string(), text));
        }
    }
    if let (Some(u), Some(first)) = (&unwrapped, pairs.first()) {
        let mut all = u.clone();
        all.extend(first.iter().cloned());
        let text = edit(source, &all);
        if text != source {
            result.push((FAMILY_BOTH.to_string(), text));
        }
    }
    let _ = slice;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_bool_shapes.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
