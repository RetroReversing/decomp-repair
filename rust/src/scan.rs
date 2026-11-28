/// Python's `str.isspace` for one character: Rust's White_Space plus the separators \x1c-\x1f.
pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

pub type Span = (usize, usize);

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
    Some(s.trim_matches(py_isspace).to_string())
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

fn one(a: &[char], b: &[char]) -> Option<(char, char)> {
    (a.len() == 1 && b.len() == 1 && a[0] != b[0]).then(|| (a[0], b[0]))
}

/// close_if: index of the bracket closing the one at `start`, depth tested only after a closer. Outer None: twin.
pub fn close_if(t: &[char], start: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    let (l, r) = one(left, right)?;
    if start < 0 { return None; }
    let mut d = 0i64;
    for i in start as usize..t.len() {
        if t[i] == l { d += 1 } else if t[i] == r { d -= 1; if d == 0 { return Some(Some(i)); } }
    }
    Some(None)
}

/// close_every: depth tested at every character; `past` answers one past the closer.
pub fn close_every(t: &[char], start: isize, left: &[char], right: &[char], past: bool) -> Option<Option<usize>> {
    let (l, r) = one(left, right)?;
    if start < 0 { return None; }
    let mut d = 0i64;
    for i in start as usize..t.len() {
        if t[i] == l { d += 1 } else if t[i] == r { d -= 1 }
        if d == 0 { return Some(Some(i + past as usize)); }
    }
    Some(None)
}

/// close_if_past: close_if, one past the closer.
pub fn close_if_past(t: &[char], start: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    close_if(t, start, left, right).map(|o| o.map(|i| i + 1))
}

/// The `}` closing the block around `start`, looking before `limit`.
pub fn enclosing_end(t: &[char], start: isize, limit: isize) -> Option<Option<usize>> {
    if start < 0 || limit < 0 || limit > t.len() as isize { return None; }
    let mut d = 0i64;
    for i in start..limit {
        match t[i as usize] {
            '{' => d += 1,
            '}' => { if d == 0 { return Some(Some(i as usize)); } d -= 1; }
            _ => {}
        }
    }
    Some(None)
}

/// open_if: bracket opening the one closed at `closing`, depth tested only after an opener.
pub fn open_if(t: &[char], closing: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    let (l, r) = one(left, right)?;
    if closing >= t.len() as isize { return None; }
    let (mut d, mut i) = (0i64, closing);
    while i >= 0 {
        let c = t[i as usize];
        if c == r { d += 1 } else if c == l { d -= 1; if d == 0 { return Some(Some(i as usize)); } }
        i -= 1;
    }
    Some(None)
}

/// open_every: depth tested at every character.
pub fn open_every(t: &[char], closing: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    let (l, r) = one(left, right)?;
    if closing >= t.len() as isize { return None; }
    let (mut d, mut i) = (0i64, closing);
    while i >= 0 {
        let c = t[i as usize];
        if c == r { d += 1 } else if c == l { d -= 1 }
        if d == 0 { return Some(Some(i as usize)); }
        i -= 1;
    }
    Some(None)
}

/// enclosing_open: the `{` of the innermost block around `at`, scanning from at-1 down to `low`.
pub fn enclosing_open(t: &[char], at: isize, low: isize) -> Option<Option<usize>> {
    if low < 0 || at - 1 >= t.len() as isize { return None; }
    let (mut d, mut i) = (0i64, at - 1);
    while i >= low {
        match t[i as usize] {
            '}' => d += 1,
            '{' => { if d == 0 { return Some(Some(i as usize)); } d -= 1; }
            _ => {}
        }
        i -= 1;
    }
    Some(None)
}

/// statement_end: the `;` at depth 0 ending the statement at `start` (one past when `past`), before `limit`.
/// With `stop_negative`, a closer with no opener is a miss. At most three openers and closers.
pub fn statement_end(t: &[char], start: isize, limit: isize, opens: &[char], closes: &[char], past: bool,
                     stop_negative: bool) -> Option<Option<usize>> {
    if start < 0 || limit < 0 || limit > t.len() as isize || opens.len() > 3 || closes.len() > 3 { return None; }
    let mut d = 0i64;
    for i in start..limit {
        let c = t[i as usize];
        if opens.contains(&c) { d += 1; }
        else if closes.contains(&c) {
            d -= 1;
            if stop_negative && d < 0 { return Some(None); }
        } else if c == ';' && d == 0 { return Some(Some(i as usize + past as usize)); }
    }
    Some(None)
}

/// The offset after the last `;`, `{` or `}` at paren depth 0 between `opening` and `at`.
pub fn last_statement_start(t: &[char], at: isize, opening: isize) -> Option<usize> {
    if opening + 1 < 0 || at > t.len() as isize { return None; }
    let (mut d, mut start) = (0i64, (opening + 1) as usize);
    for i in opening + 1..at {
        let c = t[i as usize];
        if c == '(' { d += 1 } else if c == ')' { d -= 1 }
        if d == 0 && matches!(c, ';' | '{' | '}') { start = i as usize + 1; }
    }
    Some(start)
}

/// `;`-terminated statements of t[lo..hi], leading whitespace left out of each start.
pub fn split_statements(t: &[char], lo: isize, hi: isize) -> Option<Vec<Span>> {
    if lo < 0 || hi > t.len() as isize { return None; }
    let (mut d, mut at, mut out) = (0i64, lo as usize, vec![]);
    for i in lo..hi.max(lo) {
        let i = i as usize;
        match t[i] { '(' | '[' => d += 1, ')' | ']' => d -= 1, _ => {} }
        if t[i] == ';' && d == 0 {
            while at < i && py_isspace(t[at]) { at += 1; }
            out.push((at, i + 1));
            at = i + 1;
        }
    }
    Some(out)
}

/// (begin, stop, terminator) of the text between `;`, `{`, `}` at paren depth 0 (begin past leading space).
pub fn segments(t: &[char], start: isize, end: isize) -> Option<Vec<(usize, usize, char)>> {
    if start < 0 || end > t.len() as isize { return None; }
    let (mut d, mut begin, mut found) = (0i64, start as usize, vec![]);
    for i in start..end.max(start) {
        let i = i as usize;
        let c = t[i];
        if c == '(' || c == '[' { d += 1 }
        else if c == ')' || c == ']' { d -= 1 }
        else if d == 0 && matches!(c, ';' | '{' | '}') {
            let mut lead = begin;
            while lead < i && py_isspace(t[lead]) { lead += 1; }
            found.push((lead, i, c));
            begin = i + 1;
        }
    }
    Some(found)
}

/// Top-level comma-separated argument spans of t[start..end]; the last only when not blank.
pub fn argument_spans(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize { return None; }
    let (mut d, mut begin, mut spans) = (0i64, start as usize, vec![]);
    for i in start..end.max(start) {
        let i = i as usize;
        let c = t[i];
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        if c == ',' && d == 0 { spans.push((begin, i)); begin = i + 1; }
    }
    // Python slices text[begin:end]: empty when begin >= end
    let end_u = end.max(0) as usize;
    if begin < end_u && t[begin..end_u].iter().any(|&c| !py_isspace(c)) { spans.push((begin, end_u)); }
    Some(spans)
}

/// For each offset of t[start..]: whether it lies outside every bracket.
pub fn top_level_flags(t: &[char], start: isize) -> Option<Vec<bool>> {
    if start < 0 { return None; }
    let mut d = 0i64;
    Some(t.iter().skip(start as usize).map(|&c| {
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        d == 0
    }).collect())
}

/// `;`-terminated statements of t[lo..hi] at its own level (nested blocks skipped).
pub fn top_statements(t: &[char], lo: isize, hi: isize) -> Option<Vec<Span>> {
    if lo < 0 || hi > t.len() as isize { return None; }
    let (mut d, mut begin, mut out) = (0i64, lo as usize, vec![]);
    for i in lo..hi.max(lo) {
        let i = i as usize;
        match t[i] {
            '{' => d += 1,
            '}' => { d -= 1; if d == 0 { begin = i + 1; } }
            ';' if d == 0 => { out.push((begin, i + 1)); begin = i + 1; }
            _ => {}
        }
    }
    Some(out)
}

/// `t` cut at each `token` outside parentheses (and brackets, when `square`). None: empty token.
pub fn split_top(t: &[char], token: &[char], square: bool) -> Option<Vec<Vec<char>>> {
    if token.is_empty() { return None; }
    let (mut at, mut last, mut d, mut parts) = (0usize, 0usize, 0i64, vec![]);
    while at < t.len() {
        let c = t[at];
        if c == '(' || (square && c == '[') { d += 1 }
        else if c == ')' || (square && c == ']') { d -= 1 }
        if d == 0 && c == token[0] && t[at..].starts_with(token) {
            parts.push(t[last..at].to_vec());
            at += token.len();
            last = at;
            continue;
        }
        at += 1;
    }
    parts.push(t[last..].to_vec());
    Some(parts)
}

/// `;`-terminated statements of t[lo..hi] at bracket depth 0 (`({[` against `)}]`).
pub fn statements_mixed(t: &[char], lo: isize, hi: isize) -> Option<Vec<Span>> {
    if lo < 0 || hi > t.len() as isize { return None; }
    let (mut d, mut start, mut out) = (0i64, lo as usize, vec![]);
    for i in lo..hi.max(lo) {
        let i = i as usize;
        match t[i] {
            '(' | '{' | '[' => d += 1,
            ')' | '}' | ']' => d -= 1,
            ';' if d == 0 => { out.push((start, i + 1)); start = i + 1; }
            _ => {}
        }
    }
    Some(out)
}

/// (offset, paren depth in front of it) for each offset of t[opening..end].
pub fn paren_depth_table(t: &[char], opening: isize, end: isize) -> Option<Vec<(usize, i64)>> {
    if opening < 0 || end > t.len() as isize { return None; }
    let mut d = 0i64;
    Some((opening..end.max(opening)).map(|k| {
        let row = (k as usize, d);
        match t[k as usize] { '(' => d += 1, ')' => d -= 1, _ => {} }
        row
    }).collect())
}

/// (start, end) of the top-level `&&` operands of t[low..high].
pub fn conjuncts(t: &[char], low: isize, high: isize) -> Option<Vec<Span>> {
    if low < 0 || high > t.len() as isize { return None; }
    let (mut i, mut start, mut d, mut spans) = (low as usize, low as usize, 0i64, vec![]);
    while (i as isize) < high {
        let c = t[i];
        if c == '(' || c == '[' { d += 1 }
        else if c == ')' || c == ']' { d -= 1 }
        else if d == 0 && t[i..].starts_with(&['&', '&']) {
            spans.push((start, i));
            start = i + 2;
            i += 1;
        }
        i += 1;
    }
    spans.push((start, high as usize));
    Some(spans)
}

/// Just after the `;`, `{` or `}` ending the statement before the one containing `at`, looking back to `floor + 1`.
pub fn statement_start_before(t: &[char], at: isize, floor: isize) -> Option<usize> {
    if floor < -1 || at - 1 >= t.len() as isize { return None; }
    let (mut d, mut i) = (0i64, at - 1);
    while i > floor {
        let c = t[i as usize];
        if c == ')' { d += 1 }
        else if c == '(' { d -= 1 }
        else if d <= 0 && matches!(c, ';' | '{' | '}') { return Some(i as usize + 1); }
        i -= 1;
    }
    Some((floor + 1) as usize)
}

/// The first `right` at or after `start` that no `left` in t[start..] opened.
pub fn unmatched_close(t: &[char], start: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    let (l, r) = one(left, right)?;
    if start < 0 { return None; }
    let mut d = 0i64;
    for i in start as usize..t.len() {
        if t[i] == l { d += 1 } else if t[i] == r { if d == 0 { return Some(Some(i)); } d -= 1; }
    }
    Some(None)
}

/// `text`, stripped, without parentheses that enclose all of it (repeatedly).
pub fn unwrap_parens(t: &[char]) -> Vec<char> {
    let strip = |v: &[char]| -> Vec<char> {
        let a = v.iter().position(|&c| !py_isspace(c)).unwrap_or(v.len());
        let b = v.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
        v[a..b].to_vec()
    };
    let mut text = strip(t);
    while text.first() == Some(&'(') && text.last() == Some(&')') {
        let n = text.len();
        let mut d = 0i64;
        for (i, &c) in text.iter().enumerate() {
            if c == '(' { d += 1 } else if c == ')' { d -= 1 }
            if d == 0 && i < n - 1 { return text; }
        }
        text = strip(&text[1..n - 1]);
    }
    text
}

/// close_pairs: brackets are any of `opens` against any of `closes` (at most three each).
pub fn close_pairs(t: &[char], start: isize, opens: &[char], closes: &[char], past: bool, every: bool) -> Option<Option<usize>> {
    if start < 0 || opens.len() > 3 || closes.len() > 3 { return None; }
    let mut d = 0i64;
    for i in start as usize..t.len() {
        let c = t[i];
        let mut closer = false;
        if opens.contains(&c) { d += 1 } else if closes.contains(&c) { d -= 1; closer = true; }
        if d == 0 && (every || closer) { return Some(Some(i + past as usize)); }
    }
    Some(None)
}

/// (open, close) of each outermost `{ }` group inside t[start..end].
pub fn brace_groups(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize { return None; }
    let (mut d, mut opening, mut groups) = (0i64, -1isize, vec![]);
    for i in start..end.max(start) {
        match t[i as usize] {
            '{' => { if d == 0 { opening = i; } d += 1; }
            '}' => { d -= 1; if d == 0 && opening >= 0 { groups.push((opening as usize, i as usize)); } }
            _ => {}
        }
    }
    Some(groups)
}

/// Text after the last top-level `operator` (brackets `([{` balanced), or all of it.
pub fn last_operand(t: &[char], op: &[char]) -> Option<Vec<char>> {
    if op.is_empty() { return None; }
    let (mut pos, mut last, mut d) = (0usize, 0usize, 0i64);
    while pos < t.len() {
        let c = t[pos];
        if matches!(c, '(' | '[' | '{') { d += 1 }
        else if matches!(c, ')' | ']' | '}') { d -= 1 }
        else if d == 0 && c == op[0] && t[pos..].starts_with(op) { last = pos + op.len(); pos += op.len() - 1; }
        pos += 1;
    }
    Some(t[last..].to_vec())
}

/// open_if, looking back no further than `floor` (inclusive).
pub fn open_if_floor(t: &[char], closing: isize, floor: isize, left: &[char], right: &[char]) -> Option<Option<usize>> {
    let (l, r) = one(left, right)?;
    if closing >= t.len() as isize || floor < 0 { return None; }
    let (mut d, mut i) = (0i64, closing);
    while i >= floor {
        let c = t[i as usize];
        if c == r { d += 1 } else if c == l { d -= 1; if d == 0 { return Some(Some(i as usize)); } }
        i -= 1;
    }
    Some(None)
}

/// One past the `;` ending the simple statement at `at`; none at a `{` or `}` outside `([`.
pub fn simple_statement_end(t: &[char], at: isize) -> Option<Option<usize>> {
    if at < 0 { return None; }
    let mut d = 0i64;
    for i in at as usize..t.len() {
        let c = t[i];
        if c == '(' || c == '[' { d += 1 }
        else if c == ')' || c == ']' { d -= 1 }
        else if d == 0 && (c == '{' || c == '}') { return Some(None); }
        else if d == 0 && c == ';' { return Some(Some(i + 1)); }
    }
    Some(None)
}

/// One past the first `;` before `end` whose bracket depth is zero or below.
pub fn statement_end_nonpositive(t: &[char], start: isize, end: isize) -> Option<Option<usize>> {
    if start < 0 || end > t.len() as isize { return None; }
    let mut d = 0i64;
    for i in start..end.max(start) {
        let c = t[i as usize];
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        if c == ';' && d <= 0 { return Some(Some(i as usize + 1)); }
    }
    Some(None)
}

/// The `)` closing a group of depth 1 opened before `at`; none at `;`, `{`, `}` first.
pub fn index_end(t: &[char], at: isize) -> Option<Option<usize>> {
    if at < 0 { return None; }
    let mut d = 1i64;
    for i in at as usize..t.len() {
        match t[i] {
            '(' => d += 1,
            ')' => { d -= 1; if d == 0 { return Some(Some(i)); } }
            ';' | '{' | '}' => return Some(None),
            _ => {}
        }
    }
    Some(None)
}

/// Operand spans of the depth-0 `+` operators of t[start..end] (not `++`).
pub fn top_plus(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize || end < 0 { return None; }
    let (mut begin, mut d, mut spans, n) = (start as usize, 0i64, vec![], t.len());
    for at in start..end.max(start) {
        let at = at as usize;
        let c = t[at];
        if c == '(' || c == '[' { d += 1 }
        else if c == ')' || c == ']' { d -= 1 }
        else if c == '+' && d == 0 {
            let prev = if at == 0 { t[n - 1] } else { t[at - 1] };
            if prev != '+' && (at + 1 >= n || t[at + 1] != '+') { spans.push((begin, at)); begin = at + 1; }
        }
    }
    spans.push((begin, end as usize));
    Some(spans)
}

/// Top-level comma-separated argument spans (`([` against `)]`); the last always.
pub fn split_args_paren(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize || end < 0 { return None; }
    let (mut at, mut d, mut spans) = (start as usize, 0i64, vec![]);
    for i in start..end.max(start) {
        let i = i as usize;
        match t[i] {
            '(' | '[' => d += 1,
            ')' | ']' => d -= 1,
            ',' if d == 0 => { spans.push((at, i)); at = i + 1; }
            _ => {}
        }
    }
    spans.push((at, end as usize));
    Some(spans)
}

/// argument_spans, the last span always kept (brackets `([{`).
pub fn argument_spans_all(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize || end < 0 { return None; }
    let (mut begin, mut d, mut spans) = (start as usize, 0i64, vec![]);
    for i in start..end.max(start) {
        let i = i as usize;
        let c = t[i];
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        if c == ',' && d == 0 { spans.push((begin, i)); begin = i + 1; }
    }
    spans.push((begin, end as usize));
    Some(spans)
}

/// Operand spans of a top-level sum in t[start..end] (`+` not `++` or `+=`); empty if it is no sum.
pub fn sum_operands(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize || end < 0 { return None; }
    let (mut begin, mut d, mut parts, n) = (start as usize, 0i64, vec![], t.len());
    for i in start..end.max(start) {
        let i = i as usize;
        let c = t[i];
        if c == '(' || c == '[' { d += 1 } else if c == ')' || c == ']' { d -= 1 }
        if d == 0 && c == '+' {
            if i + 1 >= n { continue; }
            if t[i + 1] == '+' || t[i + 1] == '=' { continue; }
            if i > 0 && t[i - 1] == '+' { continue; }
            parts.push((begin, i));
            begin = i + 1;
        }
    }
    if parts.is_empty() || d != 0 { return Some(vec![]); }
    parts.push((begin, end as usize));
    Some(parts)
}

/// First offset in t[begin..end] of `sep` at bracket depth 0, else -1.
pub fn first_top(t: &[char], begin: isize, end: isize, sep: &[char]) -> Option<isize> {
    if begin < 0 || end > t.len() as isize || sep.len() != 1 { return None; }
    let mut d = 0i64;
    for i in begin..end.max(begin) {
        let c = t[i as usize];
        match c { '(' | '[' | '{' => d += 1, ')' | ']' | '}' => d -= 1, _ => {} }
        if d == 0 && c == sep[0] { return Some(i); }
    }
    Some(-1)
}

/// Offset of the first `==` outside `([` that is not part of `!==`, `<==`, `>===` or `===`.
pub fn top_level_equal(t: &[char]) -> Option<usize> {
    let n = t.len();
    let mut d = 0i64;
    for pos in 0..n.saturating_sub(1) {
        let c = t[pos];
        if c == '(' || c == '[' { d += 1 } else if c == ')' || c == ']' { d -= 1 }
        if d == 0 && c == '=' && t[pos + 1] == '=' {
            if pos == 0 { continue; }
            if matches!(t[pos - 1], '!' | '<' | '>' | '=') { continue; }
            if pos + 2 < n && t[pos + 2] == '=' { continue; }
            return Some(pos);
        }
    }
    None
}

/// First `:`, `)`, `]`, `;` or `,` outside any brackets from `at`; len if none.
pub fn arm_end(t: &[char], at: isize) -> Option<usize> {
    if at < 0 { return None; }
    let mut d = 0i64;
    for i in at as usize..t.len() {
        let c = t[i];
        if c == '(' || c == '[' { d += 1 }
        else if c == ')' || c == ']' { if d == 0 { return Some(i); } d -= 1; }
        else if d == 0 && matches!(c, ':' | ';' | ',') { return Some(i); }
    }
    Some(t.len())
}

/// Offsets of each `&&` outside `([`, overlapping ones included.
pub fn and_cuts(t: &[char]) -> Vec<usize> {
    let mut d = 0i64;
    let mut cuts = vec![];
    for at in 0..t.len().saturating_sub(1) {
        let c = t[at];
        if c == '(' || c == '[' { d += 1 } else if c == ')' || c == ']' { d -= 1 }
        if d == 0 && c == '&' && t[at + 1] == '&' { cuts.push(at); }
    }
    cuts
}

/// t[start..end] with every nested block (and the braces) blanked.
pub fn depth_text(t: &[char], start: isize, end: isize) -> Option<Vec<char>> {
    if start < 0 || end > t.len() as isize { return None; }
    let mut d = 0i64;
    Some((start..end.max(start)).map(|i| match t[i as usize] {
        '{' => { d += 1; ' ' }
        '}' => { d -= 1; ' ' }
        c => if d == 0 { c } else { ' ' },
    }).collect())
}

fn boundary_char(c: char) -> bool { matches!(c, ',' | ';' | '{' | '}' | '?' | ':') }

/// Just after the `(` opening the group around `at`, or after the nearest `,;{}?:`, `&&`, `||` or plain `=` before it
/// (looking back from `at - 1` to `lo`); `lo` if none.
pub fn left_boundary(t: &[char], at: isize, lo: isize) -> Option<usize> {
    if lo < 1 || at > t.len() as isize - 1 || at < 1 { return None; }
    let (mut d, mut j) = (0i64, at - 1);
    while j >= lo {
        let c = t[j as usize];
        if c == ')' { d += 1 }
        else if c == '(' { if d == 0 { return Some(j as usize + 1); } d -= 1; }
        else if d == 0 {
            let p = t[j as usize - 1];
            if boundary_char(c) || ((c == '&' || c == '|') && p == c) { return Some(j as usize + 1); }
            if c == '=' && !matches!(p, '=' | '!' | '<' | '>') && t[j as usize + 1] != '=' { return Some(j as usize + 1); }
        }
        j -= 1;
    }
    Some(lo as usize)
}

/// The `)` closing the group around `at`, or the nearest `,;{}?:`, `&&`, `||` or plain `=` after it; `hi` if none.
pub fn right_boundary(t: &[char], at: isize, hi: isize) -> Option<usize> {
    let n = t.len();
    if at < 1 || hi > n as isize { return None; }
    let mut d = 0i64;
    for j in at..hi.max(at) {
        let j = j as usize;
        let c = t[j];
        if c == '(' { d += 1 }
        else if c == ')' { if d == 0 { return Some(j); } d -= 1; }
        else if d == 0 {
            if boundary_char(c) || ((c == '&' || c == '|') && j + 1 < n && t[j + 1] == c) { return Some(j); }
            if c == '=' && (j + 1 >= n || t[j + 1] != '=') && !matches!(t[j - 1], '=' | '!' | '<' | '>') { return Some(j); }
        }
    }
    Some(hi as usize)
}

/// Brace blocks whose `}` closes at depth 2, sorted. A `}` with no opener is left to the twin.
pub fn blocks_two_deep(t: &[char], opening: isize, end: isize) -> Option<Vec<Span>> {
    if opening < 0 || end > t.len() as isize { return None; }
    let (mut d, mut starts, mut out) = (0i64, vec![], vec![]);
    for pos in opening..end.max(opening) {
        let pos = pos as usize;
        match t[pos] {
            '{' => { d += 1; starts.push(pos); }
            '}' => {
                let start = starts.pop()?;
                if d == 2 { out.push((start, pos + 1)); }
                d -= 1;
            }
            _ => {}
        }
    }
    out.sort();
    Some(out)
}

/// (offset past the `)`, the two argument spans) of a macro call whose arguments begin at `start`; `(None, [])` when
/// there are not exactly two or it never closes.
pub fn macro_arguments(t: &[char], start: isize) -> Option<(Option<usize>, Vec<Span>)> {
    if start < 0 { return None; }
    let (mut first, mut d, mut parts) = (start as usize, 0i64, vec![]);
    for pos in start as usize..t.len() {
        match t[pos] {
            '(' => d += 1,
            ')' => {
                if d == 0 {
                    parts.push((first, pos));
                    return Some(if parts.len() == 2 { (Some(pos + 1), parts) } else { (None, vec![]) });
                }
                d -= 1;
            }
            ',' if d == 0 => { parts.push((first, pos)); first = pos + 1; }
            _ => {}
        }
    }
    Some((None, vec![]))
}

/// (`{`, its `}`) in the order they close, for the braces of t[lo..hi]; outer None: twin, inner None: they do not pair.
pub fn brace_pairs_strict(t: &[char], lo: isize, hi: isize) -> Option<Option<Vec<Span>>> {
    if lo < 0 || hi > t.len() as isize { return None; }
    let (mut stack, mut found) = (vec![], vec![]);
    for at in lo..hi.max(lo) {
        match t[at as usize] {
            '{' => stack.push(at as usize),
            '}' => match stack.pop() { Some(o) => found.push((o, at as usize)), None => return Some(None) },
            _ => {}
        }
    }
    Some(if stack.is_empty() { Some(found) } else { None })
}

/// (`{`, `}`) of every pair in t[start..end], in the order they close (a stray `}` is ignored).
pub fn block_pairs(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize { return None; }
    let (mut stack, mut found) = (vec![], vec![]);
    for i in start..end.max(start) {
        match t[i as usize] {
            '{' => stack.push(i as usize),
            '}' => if let Some(o) = stack.pop() { found.push((o, i as usize)); },
            _ => {}
        }
    }
    Some(found)
}

/// Offsets of the `{` still open at `at`, counted from `start` (a stray `}` is ignored).
pub fn open_stack(t: &[char], start: isize, at: isize) -> Option<Vec<usize>> {
    if start < 0 || at > t.len() as isize { return None; }
    let mut stack = vec![];
    for i in start..at.max(start) {
        match t[i as usize] {
            '{' => stack.push(i as usize),
            '}' => { stack.pop(); }
            _ => {}
        }
    }
    Some(stack)
}

/// Offset of the first `+` outside parentheses that is not part of `++`, else -1.
pub fn top_plus_index(t: &[char]) -> isize {
    let (n, mut d) = (t.len(), 0i64);
    for i in 0..n {
        let c = t[i];
        if c == '(' { d += 1 } else if c == ')' { d -= 1 }
        if d == 0 && c == '+' {
            let prev = if i == 0 { t[n - 1] } else { t[i - 1] };
            if prev != '+' && (i + 1 >= n || t[i + 1] != '+') { return i as isize; }
        }
    }
    -1
}

/// Offsets that begin a line (or the text) while the brace depth is 1 and are not themselves a brace, ascending.
pub fn line_starts_at_depth_one(t: &[char]) -> Vec<usize> {
    let (mut d, mut out) = (0i64, vec![]);
    for i in 0..t.len() {
        match t[i] {
            '{' => d += 1,
            '}' => d -= 1,
            _ => if d == 1 && (i == 0 || t[i - 1] == '\n') { out.push(i); },
        }
    }
    out
}

/// `;`-ended statements of t[start..end] (start past leading space); a brace ends a run.
pub fn statements_brace_reset(t: &[char], start: isize, end: isize) -> Option<Vec<Span>> {
    if start < 0 || end > t.len() as isize { return None; }
    let (mut begin, mut out) = (start as usize, vec![]);
    for i in start..end.max(start) {
        let i = i as usize;
        match t[i] {
            '{' | '}' => begin = i + 1,
            ';' => {
                let mut lead = begin;
                while lead < i + 1 && py_isspace(t[lead]) { lead += 1; }
                out.push((lead, i + 1));
                begin = i + 1;
            }
            _ => {}
        }
    }
    Some(out)
}

/// Offset of the first `op` outside parentheses with a space on each side, else -1. A match at offset 0 or at the very
/// end is left to the plain scan.
pub fn split_spaced_operator(t: &[char], op: &[char]) -> Option<isize> {
    let (n, mut d) = (t.len(), 0i64);
    for i in 0..n {
        let c = t[i];
        if c == '(' { d += 1 }
        else if c == ')' { d -= 1 }
        else if d == 0 && t[i..].starts_with(op) {
            if i == 0 || i + op.len() >= n { return None; }
            if t[i - 1] == ' ' && t[i + op.len()] == ' ' { return Some(i as isize); }
        }
    }
    Some(-1)
}

/// (argument count of the call whose `(` is at or after `start`, offset after its `)`); inner None if unbalanced.
pub fn call_argument_count(t: &[char], start: isize) -> Option<Option<(usize, usize)>> {
    if start < 0 { return None; }
    let (mut count, mut d, mut saw) = (0usize, 0i64, false);
    for i in start as usize..t.len() {
        let c = t[i];
        if c == '(' { d += 1; if d == 1 { continue; } }
        else if c == ')' { d -= 1; if d == 0 { return Some(Some((if saw { count + 1 } else { 0 }, i + 1))); } }
        else if c == ',' && d == 1 { count += 1; }
        if d >= 1 && !py_isspace(c) { saw = true; }
    }
    Some(None)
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
    #[test]
    fn bracket_walkers() {
        let t = c("f(a(b)c)d");
        assert_eq!(close_if(&t, 1, &c("("), &c(")")), Some(Some(7)));
        assert_eq!(close_if_past(&t, 1, &c("("), &c(")")), Some(Some(8)));
        assert_eq!(close_every(&t, 0, &c("("), &c(")"), true), Some(Some(1)));
        assert_eq!(open_if(&t, 7, &c("("), &c(")")), Some(Some(1)));
        assert_eq!(open_every(&t, 8, &c("("), &c(")")), Some(Some(8)));
        assert_eq!(close_if(&t, 1, &c("("), &c("(")), None);
        assert_eq!(enclosing_end(&c("a { b } c } d"), 0, 13), Some(Some(10)));
        assert_eq!(enclosing_open(&c("{ a { b } c"), 11, 0), Some(Some(0)));
        assert_eq!(statement_end(&c("f(a;b); x"), 0, 9, &c("("), &c(")"), true, false), Some(Some(7)));
        assert_eq!(statement_end(&c("a) ;"), 0, 4, &c("("), &c(")"), false, true), Some(None));
    }
    #[test]
    fn statements() {
        assert_eq!(last_statement_start(&c("a; b(;) c"), 9, -1), Some(2));
        assert_eq!(split_statements(&c("  a; b;"), 0, 7), Some(vec![(2, 4), (5, 7)]));
        assert_eq!(segments(&c("a; {b}"), 0, 6), Some(vec![(0, 1, ';'), (3, 3, '{'), (4, 5, '}')]));
        assert_eq!(argument_spans(&c("a, f(b,c), "), 0, 11), Some(vec![(0, 1), (2, 9)]));
        assert_eq!(top_level_flags(&c("a(b)"), 0), Some(vec![true, false, false, true]));
        assert_eq!(top_statements(&c("a; {b;} c;"), 0, 10), Some(vec![(0, 2), (7, 10)]));
        assert_eq!(split_top(&c("a&&(b&&c)&&d"), &c("&&"), false).unwrap().len(), 3);
        assert_eq!(statements_mixed(&c("a; {b;} c;"), 0, 10), Some(vec![(0, 2), (2, 10)]));
        assert_eq!(paren_depth_table(&c("(a)"), 0, 3), Some(vec![(0, 0), (1, 1), (2, 1)]));
        assert_eq!(conjuncts(&c("a && (b && c) && d"), 0, 18), Some(vec![(0, 2), (4, 14), (16, 18)]));
        assert_eq!(statement_start_before(&c("a; b"), 4, -1), Some(2));
        assert!(py_isspace('\x1c') && !py_isspace('a'));
    }
}
