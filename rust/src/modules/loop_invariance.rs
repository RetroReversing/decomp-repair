//! loop_invariance.py: whether an expression set before a loop still has the same value on every pass.
use super::csource::sub;
use super::integer_repair_support::{View, IDENT};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;

fn g(t: &[char]) -> String {
    t.iter().collect()
}

pub fn cast_re() -> crate::pyre::Regex {
    re(&format!(
        r"\(\s*(?:const\s+)?(?:(?:(?:unsigned|signed)(?:\s+(?:char|short|int|long))*|struct\s+{IDENT}|[su](?:8|16|32|64)|u?int(?:8|16|32|64|ptr)_t|size_t|char|short|int|long|float|double|f32|f64|void)[\s*]*|{IDENT}\s*\*[\s*]*)\)"
    ))
}

pub fn declared(part: &View, name: &[char]) -> Option<Text> {
    let head = slice(&part.clean, 0, part.opening);
    let lp = head.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
    let params = match head.iter().rposition(|&c| c == ')') {
        Some(rp) if rp >= lp => &head[lp..rp],
        _ => &[],
    };
    let body = slice(&part.clean, part.opening, part.end);
    let n = g(&escape(name));
    let tail = format!(r"\s*(?!(?:return|else|case|goto|do)\b)(?P<type>[A-Za-z_][\w ]*?[\s*]+)\b{n}\b\s*(?=[;,=)]|$)");
    let body_hit = re_m(&format!(r"(?:^|[;{{}}]){tail}")).search(body, 0);
    let (src, hit) = match body_hit {
        Some(h) => (body, h),
        None => {
            let ph = re_m(&format!(r"(?:^|,){tail}")).search(params, 0)?;
            (params, ph)
        }
    };
    let words: Vec<&[char]> = grp(src, &hit, 1)
        .unwrap()
        .split(|&c| crate::scan::py_isspace(c))
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() || words.iter().any(|w| *w == cs("extern").as_slice() || *w == cs("static").as_slice()) {
        return None;
    }
    let mut joined = vec![];
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        joined.extend_from_slice(w);
    }
    Some(joined)
}

pub fn written(text: &[char], name: &[char]) -> bool {
    let n = g(&escape(name));
    re(&format!(
        r"\b{n}\b\s*(?:=(?!=)|\+\+|--|(?:[-+*/|&^%]|<<|>>)=)|(?:\+\+|--)\s*{n}\b|(?<!&)&\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

fn escaped(part: &View, name: &[char]) -> bool {
    let body = sub(&cast_re(), part.body(), &[' ']);
    let n = g(&escape(name));
    for hit in re(&format!(r"(?<!&)&[\s(]*{n}\b")).find_all(&body) {
        let before = rstrip(&body[..hit[0].unwrap()]);
        if re(r"\breturn$").search(before, 0).is_some() || re(r"[\w\]]$").search(before, 0).is_none() {
            return true;
        }
    }
    false
}

pub fn stable(part: &View, expression: &[char], between: &[char]) -> bool {
    let casted = sub(&cast_re(), expression, &[' ']);
    let plain = rstrip(lstrip(&casted));
    if re(r"\+\+|--|<<=|>>=|(?<![=!<>])=(?!=)").search(plain, 0).is_some() {
        return false;
    }
    for star in re(r"\*").find_all(plain) {
        let before = rstrip(&plain[..star[0].unwrap()]);
        if re(r"[\w)]$").search(before, 0).is_none() {
            return false;
        }
    }
    let word_re = re(&format!(r"(?<![\w.])(?<!->)\b(?P<v>{IDENT})\b(?P<after>\s*[(\[.]|\s*->)?"));
    for word in word_re.find_all(plain) {
        if grp(plain, &word, 2).is_some_and(|a| !a.is_empty()) {
            return false;
        }
        let before = rstrip(&plain[..word[0].unwrap()]);
        if before.last() == Some(&'&')
            && !(before.len() >= 2 && before[before.len() - 2] == '&')
            && re(r"[\w\])]$").search(rstrip(&before[..before.len() - 1]), 0).is_none()
        {
            continue;
        }
        let v = grp(plain, &word, 1).unwrap();
        if declared(part, v).is_none() || written(between, v) || escaped(part, v) {
            return false;
        }
    }
    true
}

fn once_block(before_brace: &[char]) -> bool {
    let head = rstrip(before_brace);
    if re(r"\belse$").search(head, 0).is_some() {
        return true;
    }
    for hit in finditer(&re(r"(?:^|[;{}]|\belse)\s*if\s*\("), head, 0, head.len()) {
        if close(head, hit[1].unwrap() - 1, '(', ')') == Some(head.len()) {
            return true;
        }
    }
    false
}

pub fn runs_each_time(before: &[char], start_span: (usize, usize)) -> bool {
    let lead = rstrip(&before[..start_span.0]);
    if lead.last().is_some_and(|c| !";{}".contains(*c)) || re(r"\bgoto\b").search(before, 0).is_some() {
        return false;
    }
    let between = &before[start_span.1..];
    let mut opened: Vec<usize> = vec![];
    for brace in re(r"[{}]").find_all(between) {
        let at = brace[0].unwrap();
        if between[at] == '{' {
            opened.push(at);
        } else if !opened.is_empty() {
            opened.pop();
        } else {
            return false;
        }
    }
    opened.into_iter().all(|at| once_block(&between[..at]))
}
