/// pattern_repairs.close: the position just past the bracket closing the one at `start`.
/// Outer `None`: use the Python twin. Inner `None`: no closer.
pub fn close(t: &[char], start: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    if start < 0 || left.len() != 1 || right.len() != 1 {
        return None;
    }
    let (l, r, start) = (left[0], right[0], start as usize);
    if l == r {
        return Some((start < t.len()).then_some(start + 1));
    }
    if start >= t.len() {
        return Some(None);
    }
    if t[start] != l && t[start] != r {
        return Some(Some(start + 1));
    }
    let mut depth = 0i64;
    for (pos, &c) in t.iter().enumerate().skip(start) {
        if c == l {
            depth += 1;
        } else if c == r {
            depth -= 1;
        } else {
            continue;
        }
        if depth == 0 {
            return Some(Some(pos + 1));
        }
    }
    Some(None)
}

/// c_scan.close: index of the bracket closing the one at `opening`, or -1.
pub fn c_close(t: &[char], opening: isize, left: &[char], right: &[char]) -> Option<isize> {
    if opening < 0 || left.len() != 1 || right.len() != 1 {
        return None;
    }
    let (l, r) = (left[0], right[0]);
    let mut depth = 0i64;
    for i in opening as usize..t.len() {
        if t[i] == l {
            depth += 1;
        } else if t[i] == r {
            depth -= 1;
            if depth == 0 {
                return Some(i as isize);
            }
        }
    }
    Some(-1)
}

/// c_scan.enclosing_block: the `{` of the innermost block around `at` (not before `lo`), or -1.
pub fn c_enclosing_block(t: &[char], at: isize, lo: isize) -> Option<isize> {
    let n = t.len() as isize;
    if lo < 0 || at > n + 1 || (at == n + 1 && at - 1 >= lo) {
        return None;
    }
    let (mut depth, mut i) = (0, at - 1);
    while i >= lo {
        match t[i as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
        i -= 1;
    }
    Some(-1)
}

/// c_scan.header_before: the statement header just before the `{` at `opening` (trimmed).
pub fn c_header_before(t: &[char], opening: isize) -> Option<String> {
    if opening < 0 || opening as usize > t.len() {
        return None;
    }
    let (mut depth, mut i) = (0, opening - 1);
    while i >= 0 {
        match t[i as usize] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth == 0 => break,
            _ => {}
        }
        i -= 1;
    }
    let s: String = t[(i + 1) as usize..opening as usize].iter().collect();
    Some(s.trim().to_string())
}

/// Brace depth after each character of t[start..end]. `None`: use the twin (NotImplemented).
pub fn brace_depths(t: &[char], start: isize, end: isize) -> Option<Vec<i64>> {
    if start < 0 || end > t.len() as isize {
        return None;
    }
    let mut d = 0;
    Some((start..end.max(start)).map(|i| {
        match t[i as usize] { '{' => d += 1, '}' => d -= 1, _ => {} }
        d
    }).collect())
}

/// Offsets of the top-level `sep` in t[begin..end] with `([{` balanced.
pub fn top_split(t: &[char], begin: isize, end: isize, sep: &[char]) -> Option<Vec<usize>> {
    if begin < 0 || end > t.len() as isize || sep.len() != 1 {
        return None;
    }
    let mut d = 0i64;
    let mut found = vec![];
    for i in begin..end.max(begin) {
        let c = t[i as usize];
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        if d == 0 && c == sep[0] {
            found.push(i as usize);
        }
    }
    Some(found)
}

/// Offsets just after each top-level `;` (parentheses and brackets balanced), past spaces and tabs.
pub fn boundaries(t: &[char]) -> Vec<usize> {
    let (mut d, mut ends) = (0i64, vec![]);
    for (i, &c) in t.iter().enumerate() {
        match c { '(' | '[' => d += 1, ')' | ']' => d -= 1, _ => {} }
        if c == ';' && d == 0 {
            let mut e = i + 1;
            while e < t.len() && (t[e] == ' ' || t[e] == '\t') { e += 1; }
            ends.push(e);
        }
    }
    ends
}

/// Net brace depth of t[start..end].
pub fn brace_balance(t: &[char], start: isize, end: isize) -> Option<i64> {
    if start < 0 || end > t.len() as isize {
        return None;
    }
    let mut d = 0;
    for i in start..end.max(start) {
        match t[i as usize] { '{' => d += 1, '}' => d -= 1, _ => {} }
    }
    Some(d)
}

/// Offset after the first top-level comma at or after `start`, else len.
pub fn next_argument(t: &[char], start: isize) -> Option<usize> {
    if start < 0 {
        return None;
    }
    let mut d = 0i64;
    for i in start as usize..t.len() {
        let c = t[i];
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        if d == 0 && c == ',' {
            return Some(i + 1);
        }
    }
    Some(t.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(s: &str) -> Vec<char> { s.chars().collect() }

    #[test]
    fn close_matches_nested() {
        assert_eq!(close(&c("f(a(b)c)d"), 1, &c("("), &c(")")), Some(Some(8)));
        assert_eq!(close(&c("f(a"), 1, &c("("), &c(")")), Some(None));
        assert_eq!(close(&c("abc"), 1, &c("("), &c(")")), Some(Some(2)));
        assert_eq!(close(&c("abc"), -1, &c("("), &c(")")), None);
        assert_eq!(close(&c("é(x)"), 1, &c("("), &c(")")), Some(Some(4)));
    }
    #[test]
    fn c_close_and_block() {
        let t = c("{ a { b } c }");
        assert_eq!(c_close(&t, 0, &c("{"), &c("}")), Some(12));
        assert_eq!(c_close(&t, 4, &c("{"), &c("}")), Some(8));
        assert_eq!(c_enclosing_block(&t, 6, 0), Some(4));
        assert_eq!(c_enclosing_block(&c("x"), 1, 0), Some(-1));
    }
    #[test]
    fn header() {
        assert_eq!(c_header_before(&c("a; if (x;y) {"), 12).as_deref(), Some("if (x;y)"));
    }
    #[test]
    fn splitting() {
        assert_eq!(top_split(&c("a,(b,c),d"), 0, 9, &c(",")), Some(vec![1, 7]));
        assert_eq!(next_argument(&c("f(a,b),c"), 0), Some(7));
        assert_eq!(next_argument(&c("abc"), 0), Some(3));
        assert_eq!(boundaries(&c("a; b(;);  c")), vec![3, 10]);
        assert_eq!(brace_balance(&c("{{}"), 0, 3), Some(1));
        assert_eq!(brace_depths(&c("{a}"), 0, 3), Some(vec![1, 1, 0]));
    }
}
