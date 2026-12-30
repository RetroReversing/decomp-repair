//! narrow_return_compare.py: a callee's narrow return type and an offset compare, written as the int the game compared.
//! `variants` answers `None` (keep the Python) when a compared literal is one `int(text, 0)` rejects (a decimal with a
//! leading zero) or holds more than 30 digits.
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::cs;

const FAMILY: &str = "narrow_return_compare";
const LIMIT: usize = 6;
type S = Vec<char>;
type M = Vec<Option<usize>>;

fn signed_locals(part: &View) -> Vec<S> {
    let local = re_m(&format!(
        r"^[ \t]*(?:register[ \t]+)?((?:signed[ \t]+)?(?:char|short|int|long)|s8|s16|s32)[ \t]+({IDENT}(?:[ \t]*,[ \t]*{IDENT})*)[ \t]*;"
    ));
    let ident = re(IDENT);
    let mut out: Vec<S> = vec![];
    for hit in finditer(&local, &part.clean, part.opening + 1, part.end) {
        let raw: String = part.clean[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
        let ty = raw.split([' ', '\t']).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
        if ["s8", "s16", "s32", "int", "short", "char", "signed char", "signed short", "signed int", "long"].contains(&ty.as_str()) {
            let names = &part.clean[hit[4].unwrap()..hit[5].unwrap()];
            for m in ident.find_all(names) {
                let n = names[m[0].unwrap()..m[1].unwrap()].to_vec();
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// `_value(text)`: `int(text.rstrip('uUlL'), 0)`; `None` when Python raises or the value is out of range here.
fn value(t: &[char]) -> Option<i128> {
    let mut end = t.len();
    while end > 0 && "uUlL".contains(t[end - 1]) {
        end -= 1;
    }
    let t = &t[..end];
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    if t.len() > 30 || t.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let s: String = t.iter().collect();
    let v = if s.len() > 1 && (s.starts_with("0x") || s.starts_with("0X")) {
        i128::from_str_radix(&s[2..], 16).ok()?
    } else {
        if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
            return None;
        }
        s.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn folds(part: &View, signed: &[S]) -> Option<Vec<Edit>> {
    let mut out = vec![];
    let pattern = re(&format!(
        r"(?<![\w)])(-?{NUMBER})\s*([<>]=?)\s*\(\s*({IDENT})\s*([+-])\s*({NUMBER})\s*\)|\(\s*({IDENT})\s*([+-])\s*({NUMBER})\s*\)\s*([<>]=?)\s*(-?{NUMBER})"
    ));
    let c = &part.clean;
    for hit in finditer(&pattern, c, part.opening + 1, part.end) {
        let g = |k: usize| -> S { c[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec() };
        let (x, op, k, cc, sign): (S, S, i128, i128, char) = if hit[6].is_some() {
            let flipped = match g(2).iter().collect::<String>().as_str() {
                "<" => ">",
                ">" => "<",
                "<=" => ">=",
                _ => "<=",
            };
            (g(3), cs(flipped), value(&g(1))?, value(&g(5))?, g(4)[0])
        } else {
            (g(6), g(9), value(&g(10))?, value(&g(8))?, g(7)[0])
        };
        // `(u32) (x - 0x100) < 3` is also false below 0x100: an unsigned or narrower compare keeps its subtraction
        let before: String = c[..hit[0].unwrap()].iter().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
        let cast = re(r"\(\s*(?:u32|u16|u8|s16|s8|unsigned[\w\s]*)\)\s*$").search(&cs(&before), 0).is_some();
        let suffixed = [1, 5, 8, 10].iter().any(|&k| hit[2 * k].is_some() && g(k).iter().any(|&d| d == 'u' || d == 'U'));
        if !signed.contains(&x) || cast || suffixed {
            continue;
        }
        let mut shift = k - if sign == '+' { cc } else { -cc };
        let mut op = op;
        if op == cs(">") {
            op = cs(">=");
            shift += 1;
        }
        let mut rep = x.clone();
        rep.push(' ');
        rep.extend(op);
        rep.extend(cs(&format!(" {shift}")));
        out.push((hit[0].unwrap(), hit[1].unwrap(), rep));
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(S, S)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let region = &part.clean[part.opening..part.end];
    let called: Vec<S> = finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*\(")), region, 0, usize::MAX)
        .iter()
        .map(|m| region[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let narrow = r"(?:volatile\s+)?(?:unsigned\s+(?:short|char)|signed\s+(?:short|char)|short|char|[su](?:8|16))";
    let decl = re_m(&format!(r"^([ \t]*)({narrow})([ \t]+\**[ \t]*)({IDENT})\s*\(\s*\)\s*;"));
    let declarations: Vec<Edit> = finditer(&decl, &part.clean, 0, part.opening)
        .iter()
        .filter(|h: &&M| {
            let n = &part.clean[h[8].unwrap()..h[9].unwrap()];
            called.iter().any(|c| c == n) && n != name
        })
        .map(|h| (h[4].unwrap(), h[5].unwrap(), cs("s32")))
        .collect();
    let fold = folds(&part, &signed_locals(&part))?;
    let mut out: Vec<S> = vec![];
    if !declarations.is_empty() && !fold.is_empty() {
        let all: Vec<Edit> = declarations.iter().chain(fold.iter()).cloned().collect();
        out.push(edit(source, &all));
    }
    if !declarations.is_empty() {
        out.push(edit(source, &declarations));
        if declarations.len() > 1 {
            for one in &declarations {
                out.push(edit(source, std::slice::from_ref(one)));
            }
        }
    }
    if !fold.is_empty() {
        out.push(edit(source, &fold));
    }
    let mut unique: Vec<S> = vec![];
    for t in out {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    Some(unique.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_return_compare.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsigned_range_test_keeps_both_bounds() {
        let body = |t: &str| format!("void f(s32 x) {{\n    s32 v;\n\n    v = g(x);\n    if ({t}) {{\n        h();\n    }}\n}}\n");
        let made = |t: &str| variants(&cs(&body(t)), &cs("f")).map_or(vec![], |v| v).iter().any(|c| c.1.iter().collect::<String>().contains("v < "));
        assert!(made("(v - 0x100) < 3"));
        assert!(!made("(u32) (v - 0x100) < 3"));
        assert!(!made("(v - 0x100) < 3U"));
    }
}
