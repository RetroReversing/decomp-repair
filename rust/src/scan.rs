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
}
