//! local_inline_repairs.py: inline a once-assigned local at one of its uses, or all of them. `variants` and
//! `measured_record_copy_inline` are complete; the latter answers `None` (keep the Python) where Python's `int(x, 0)` raises
//! (a decimal offset with a leading zero in the rows). The native `_scan.enclosing_end` kernel answers what the pure-Python
//! `_python_block_end` does, so the latter is what is ported.
use super::csource::blank;
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp, int0, lstrip, rstrip, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "single_use_inline";
const TYPE: &str = r"(?:register\s+)?(?:void(?=\s*\*)|unsigned\s+(?:char|short|int)|[su](?:8|16|32)|int|short|char|f32)\s*\**";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}

pub fn plain(expression: &[char]) -> bool {
    re(r"[\w\s()+\-*/%&|^~<>!.\[\]]+\Z").match_at(expression, 0).is_some()
        && !has(
            r"\w\s*\(|\+\+|--|(?:^|[(+\-*/%&|^~<>!\[])\s*&(?!\s*D_[0-9A-Fa-f]+\b)|&(?=[A-Za-z_(])(?!D_[0-9A-Fa-f]+\b)",
            expression,
        )
}

pub fn changed(name: &str, text: &[char]) -> bool {
    has(
        &format!(r"(?<![*\w]){name}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{name}\s*(?:\+\+|--)|(?:\+\+|--)\s*{name}\b|(?&)\s*{name}\b"),
        text,
    )
}

/// Whether reading `expression` again is another access: it names something the file declares or defines as volatile, or a
/// hardware register.
pub fn volatile_read(clean: &[char], expression: &[char]) -> bool {
    const WORD: &str = r"\b(?:volatile|v[us](?:8|16|32|64))\b";
    has(WORD, expression)
        || re(r"(?<!\w)[A-Za-z_]\w*").find_all(expression).iter().any(|m| {
            let name = st(&expression[m[0].unwrap()..m[1].unwrap()]);
            name.starts_with("REG_")
                || re_m(&format!(r"{WORD}[^;(){{}}\n]*\b{name}\b|^[ \t]*#[ \t]*define[ \t]+{name}\b[^\n]*{WORD}")).search(clean, 0).is_some()
        })
}

/// `(start, stop, local, expression start, expression end)`.
type Assignment = (usize, usize, Text, usize, usize);

fn assignments(clean: &[char], base: usize, end: usize) -> Vec<Assignment> {
    let text = &clean[base..end.min(clean.len())];
    let mut out = vec![];
    for d in re_m(&format!(r"^[ \t]*{TYPE}\s*(\w+)\s*=\s*([^;{{}}]+);")).find_all(text) {
        out.push((base + d[0].unwrap(), base + d[1].unwrap(), text[d[2].unwrap()..d[3].unwrap()].to_vec(), base + d[4].unwrap(), base + d[5].unwrap()));
    }
    for d in re_m(&format!(r"^[ \t]*{TYPE}\s*(\w+)\s*;")).find_all(text) {
        let local = text[d[2].unwrap()..d[3].unwrap()].to_vec();
        let de = d[1].unwrap();
        let tail = &text[de..];
        let later = re_m(&format!(r"(?:^[ \t]*|(?<=;)[ \t]+){}\s*=\s*([^;{{}}=][^;{{}}]*);", st(&local))).search(tail, 0);
        if let Some(l) = later {
            out.push((base + de + l[0].unwrap(), base + de + l[1].unwrap(), local, base + de + l[2].unwrap(), base + de + l[3].unwrap()));
        }
    }
    out
}

fn index_from(t: &[char], needle: &[char], from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i..].starts_with(needle))
}

pub fn adjacent(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let (clean, base) = (&part.clean, part.opening + 1);
    let region = &clean[base..part.end.min(clean.len())];
    let pat = re_m(r"((?:^[ \t]*|(?<=;)[ \t]+))(\w+)\s*=\s*([^;{}=][^;{}]*);[ \t]*\n([ \t]*[^;{}\n]+;)");
    let mut result = vec![];
    for decl in pat.find_all(region) {
        let local = region[decl[4].unwrap()..decl[5].unwrap()].to_vec();
        let nxt = region[decl[8].unwrap()..decl[9].unwrap()].to_vec();
        let l = st(&local);
        let eq_idx = nxt.iter().position(|&c| c == '=');
        let head: &[char] = match eq_idx {
            Some(i) => &nxt[..i],
            None => &nxt,
        };
        if !has(&format!(r"^\s*[*\w\[\]().+\- >]*=\s*(?:\([^()]*\)\s*)?{l}\s*;$"), &nxt)
            || has(&format!(r"\w\s*\(\s*[^)]*\)\s*[^;]*\b{l}"), head)
        {
            continue;
        }
        let rest = &clean[base + decl[1].unwrap()..part.end.min(clean.len())];
        if has(&format!(r"\b{l}\b"), rest) || re(&format!(r"\b{l}\b")).find_all(&nxt).len() != 1 {
            continue;
        }
        let mut stripped = st(&nxt);
        stripped = stripped.replace("(u8 *)", "").replace("(u32)", "");
        if has(r"\w\s*\(\s*[^)]*\)\s*\(|\+\+|--", &nxt) || has(r"\b\w+\s*\(", &cs(&stripped)) {
            continue;
        }
        let expression = strip(&source[base + decl[6].unwrap()..base + decl[7].unwrap()]).to_vec();
        let Some(eq) = eq_idx else { continue };
        let Some(off) = index_from(&nxt, &local, eq) else { continue };
        let use_at = base + decl[8].unwrap() + off;
        let (start, end) = (base + decl[0].unwrap(), base + decl[7].unwrap() + 1);
        let mid_line = start > 0 && source[start - 1] != '\n';
        let Some(nl) = (end..source.len()).find(|&i| source[i] == '\n') else { continue };
        let mut paren = cs("(");
        paren.extend_from_slice(&expression);
        paren.push(')');
        let e: Vec<Edit> = vec![(use_at, use_at + local.len(), paren), (start, nl + if mid_line { 0 } else { 1 }, vec![])];
        result.push((cs(FAMILY), edit(source, &e)));
    }
    result
}

pub fn block_end(clean: &[char], base: usize, start: usize, end: usize) -> Option<usize> {
    let seg = &clean[base..start];
    let depth = seg.iter().filter(|&&c| c == '{').count() as i64 - seg.iter().filter(|&&c| c == '}').count() as i64;
    if depth == 0 {
        return Some(end);
    }
    if depth < 0 {
        return None;
    }
    let mut level = 0i64;
    for index in start..end.min(clean.len()) {
        match clean[index] {
            '{' => level += 1,
            '}' => {
                level -= 1;
                if level < 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The names `expression` reads memory through (`*p`, `p->m`, `p[k]`, `M2C_FIELD(p, ..)`): what a store through one may change.
fn read_through(expression: &[char]) -> BTreeSet<String> {
    // a star before `)` or another star is a cast's, one after a value is a product's
    if !has(r"->|\[|\bM2C_FIELD\s*\(|(?:^|[(,=+\-*/%&|^~<>!?:)])\s*\*+\s*[\w(]", expression) {
        return BTreeSet::new();
    }
    re(r"(?<![\w.])(?<!->)[A-Za-z_]\w*(?!\s*\*+\s*\))").find_all(expression).iter().map(|m| st(&expression[m[0].unwrap()..m[1].unwrap()])).collect()
}

/// `p->m`, `p[3]` or `M2C_FIELD(p, T, 4)` whole, as the pointer and the place; two such places of one pointer that differ are apart.
fn one_place(text: &[char]) -> Option<(String, String)> {
    let text = strip(text);
    let shape = re(r"^(?:M2C_FIELD\(\s*(\w+)\s*,[^,()]*,\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)|(\w+)\s*(->\s*\w+|\[\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\])((?:\.\w+)*))$");
    let m = shape.search(text, 0)?;
    let part = |k: usize| m[2 * k].map_or(String::new(), |a| st(&text[a..m[2 * k + 1].unwrap()]));
    Some(if m[2].is_some() { (part(1), format!("@{:?}", int0(&cs(&part(2))).ok()?)) } else { (part(3), part(4) + &part(5)) })
}

/// Where `text` stores through memory: `(position, what is stored to)`.
fn stores(text: &[char]) -> Vec<(usize, Text)> {
    let mut out = vec![];
    for m in re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--").find_all(text) {
        let (at, end) = (m[0].unwrap(), m[1].unwrap());
        let step = matches!(text[at..end], ['+', '+'] | ['-', '-']);
        // what stands before it, back to where the expression starts
        let (mut depth, mut k) = (0i32, at);
        while k > 0 {
            match text[k - 1] {
                ')' | ']' => depth += 1,
                '(' | '[' if depth == 0 => break,
                '(' | '[' => depth -= 1,
                ';' | '{' | '}' | ',' | '=' | '?' | ':' if depth == 0 => break,
                _ => {}
            }
            k -= 1;
        }
        let mut place = strip(&text[k..at]).to_vec();
        if step && place.is_empty() || step && matches!(place.last(), Some('+' | '-' | '*' | '/' | '&' | '|' | '<' | '>')) {
            let stop = (end..text.len()).find(|&i| matches!(text[i], ';' | ',' | '{' | '}')).unwrap_or(text.len());
            place = strip(&text[end..stop]).to_vec();
        }
        if has(r"->|\[|\*|\.|\bM2C_FIELD\b", &place) {
            out.push((at, place));
        }
    }
    out
}

/// Whether a read of `expression` at `position` may see a store made since `from`, through a pointer it reads memory through,
/// or a call that was given that pointer: `cur = *p; *p = cur + 1; x = T[cur];` is not `x = T[*p];`. A store in an arm that
/// doesn't lead to the read doesn't count; one later in a loop around the read does.
pub fn stored_before(clean: &[char], from: usize, position: usize, stop: usize, expression: &[char]) -> bool {
    let through = read_through(expression);
    if through.is_empty() || position <= from {
        return false;
    }
    let stop = stop.min(clean.len());
    // the blocks opened since: which hold the read, and where each ends
    let mut blocks: Vec<(usize, usize)> = vec![];
    let mut open = vec![];
    for k in from..stop {
        match clean[k] {
            '{' => open.push(k),
            '}' => if let Some(o) = open.pop() { blocks.push((o, k)) },
            _ => {}
        }
    }
    let jumps = has(r"\bgoto\b", &clean[from..stop]);
    let looped = |o: usize| has(r"\b(?:for|while)\s*\([^{};]*(?:;[^{};]*;[^{}]*)?\)\s*$|\bdo\s*$", &clean[from..o]);
    let reach = blocks.iter().filter(|b| b.0 < position && position < b.1 && looped(b.0)).map(|b| b.1).max().unwrap_or(position);
    let reach = if jumps { stop } else { reach };
    // the arm at `k`, past `if (..)`: a block or one statement
    let arm = |k: usize| -> usize {
        let k = (k..stop).find(|&i| !clean[i].is_whitespace()).unwrap_or(stop);
        blocks.iter().find(|b| b.0 == k).map_or_else(|| (k..stop).find(|&i| clean[i] == ';').unwrap_or(stop), |b| b.1)
    };
    let elsewhere = |at: usize| -> bool {
        let Some(outer) = blocks.iter().filter(|b| b.0 < at && at < b.1 && !(b.0 < position && position < b.1)).max_by_key(|b| b.1 - b.0) else { return false };
        if jumps || reach > position && at > position {
            return false;
        }
        if has(r"(?:^|[;{}])\s*return\b[^;{}]*;\s*$", &clean[outer.0..outer.1]) {
            return true;
        }
        let mut end = outer.1;
        while let Some(m) = re(r"^\s*else\b(\s*if\s*\()?").match_at(&clean[end + 1..stop], 0) {
            let mut k = end + 1 + m[1].unwrap();
            if m[2].is_some() {
                let mut depth = 1;
                while k < stop && depth > 0 {
                    depth += (clean[k] == '(') as i32 - (clean[k] == ')') as i32;
                    k += 1;
                }
            }
            end = arm(k);
            if position <= end {
                return true;
            }
        }
        false
    };
    let region = &clean[from..reach.min(stop)];
    let read = one_place(expression);
    let named = |t: &[char]| through.iter().any(|n| has(&format!(r"(?<![\w.])(?<!->){n}\b"), t));
    let stored = stores(region).into_iter().any(|(at, place)| {
        let apart = matches!((&read, one_place(&place)), (Some(a), Some(b)) if a.0 == b.0 && a.1[..1] == b.1[..1] && !a.1.starts_with(&b.1) && !b.1.starts_with(&a.1));
        named(&place) && !apart && !elsewhere(from + at)
    });
    stored || re(r"(?<!\w)(?!(?:if|while|for|switch|return|sizeof|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(([^;{}]*)\)").find_all(region).iter().any(|m| {
        let given = &region[m[2].unwrap()..m[3].unwrap()];
        // the pointer itself, not what it points at
        through.iter().any(|n| has(&format!(r"(?:^|,)\s*(?:\([^()]*\)\s*)?{n}\s*(?:,|\)|$)"), given)) && !elsewhere(from + m[0].unwrap())
    })
}

fn spelled(clean: &[char], position: usize, local_len: usize, expression: &[char]) -> Text {
    if re(r"\w+\Z").match_at(expression, 0).map_or(false, |m| m[1] == Some(expression.len())) {
        return expression.to_vec();
    }
    let before = rstrip(&clean[..position]).last().copied();
    let after = lstrip(&clean[(position + local_len).min(clean.len())..]).first().copied();
    if before == Some('[') && after == Some(']') {
        return expression.to_vec();
    }
    let mut t = cs("(");
    t.extend_from_slice(expression);
    t.push(')');
    t
}

/// `variants(source, name, limit=8)`.
pub fn variants(source: &[char], name: &[char], limit: usize) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = adjacent(source, &part);
    let literal = re(r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\Z");
    for (start, end, local, first, last) in assignments(clean, part.opening + 1, part.end) {
        let expression = strip(&source[first..last]).to_vec();
        if !plain(&expression) {
            continue;
        }
        let Some(stop) = block_end(clean, part.opening + 1, start, part.end) else { continue };
        let body = &clean[end..stop];
        let l = st(&local);
        let operands: BTreeSet<String> =
            re(r"(?<![\w&])[A-Za-z_]\w*").find_all(&expression).iter().map(|m| st(&expression[m[0].unwrap()..m[1].unwrap()])).collect();
        if changed(&l, body) || operands.iter().any(|o| changed(o, body)) {
            continue;
        }
        let uses: Vec<usize> = re(&format!(r"\b{l}\b")).find_all(body).iter().map(|h| end + h[0].unwrap()).collect();
        let every = uses.len();
        let uses: Vec<usize> = uses.into_iter().filter(|&u| !stored_before(clean, end, u, stop, &expression)).collect();
        let needed = if literal.match_at(&expression, 0).is_some() { 1 } else { 2 };
        if every < needed || uses.is_empty() || volatile_read(clean, &expression) {
            continue;
        }
        let edits: Vec<Vec<Edit>> = uses.iter().map(|&u| vec![(u, u + local.len(), spelled(clean, u, local.len(), &expression))]).collect();
        let mut groups = edits.clone();
        if uses.len() > 1 && uses.len() == every {
            // with more uses than the limit has room for, the every-use child goes first or it is never made
            let at = if result.len() + uses.len() >= limit { 0 } else { groups.len() };
            groups.insert(at, edits.iter().flatten().cloned().collect());
        }
        for group in groups {
            result.push((cs(FAMILY), edit(source, &group)));
        }
        if result.len() >= limit {
            break;
        }
    }
    result.truncate(limit);
    result
}

fn int_or_zero(t: Option<&[char]>) -> Result<i128, ()> {
    match t {
        None => Ok(0),
        Some(t) => Ok(int0(t).map_err(|_| ())?.ok_or(())? as i128),
    }
}

fn indexed_copy_registers(rows: &[Row]) -> Result<bool, ()> {
    let read = cs(r"lw (\$\w+), (?:(0x[0-9a-f]+|[0-9]+))?\((\$\w+)\)");
    let n = rows.len();
    if n < 4 {
        return Ok(false);
    }
    for i in 0..n - 3 {
        let (target, current) = (&rows[i].1, &rows[i].2);
        let (Some(left), Some(right)) = (fullmatch(&[&read], 0, target), fullmatch(&[&read], 0, current)) else { continue };
        if int_or_zero(grp(target, &left, 2))? != 0 {
            continue;
        }
        if int_or_zero(grp(current, &right, 2))? != 0 {
            continue;
        }
        let (l1, l3) = (grp(target, &left, 1).unwrap(), grp(target, &left, 3).unwrap());
        let (r1, r3) = (grp(current, &right, 1).unwrap(), grp(current, &right, 3).unwrap());
        if l1 == l3 || (l1, l3) != (r3, r1) {
            continue;
        }
        let mut all = true;
        for (step, row) in [4i128, 8].iter().zip(&rows[i + 1..i + 3]) {
            let (a, b) = (fullmatch(&[&read], 0, &row.1), fullmatch(&[&read], 0, &row.2));
            let (Some(a), Some(b)) = (a, b) else {
                all = false;
                break;
            };
            let (a1, b1) = (grp(&row.1, &a, 1).unwrap(), grp(&row.2, &b, 1).unwrap());
            if a1 != b1 {
                all = false;
                break;
            }
            let (ao, bo) = (int_or_zero(grp(&row.1, &a, 2))?, int_or_zero(grp(&row.2, &b, 2))?);
            if !(ao == bo && bo == *step && grp(&row.1, &a, 3).unwrap() == l3 && grp(&row.2, &b, 3).unwrap() == r3) {
                all = false;
                break;
            }
        }
        if !all {
            continue;
        }
        let (store, old_store) = (&rows[i + 3].1, &rows[i + 3].2);
        let lead = cs(&format!("sw {}, ", st(l1)));
        if store.starts_with(&lead) && store.ends_with(&cs("($sp)")) {
            let mut expected = cs(&format!("sw {}, ", st(r1)));
            expected.extend_from_slice(&store[lead.len()..]);
            if *old_store == expected {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// `measured_record_copy_inline(source, name, rows, header='')`: `rows` are `(marker, target, candidate)`. `None`: Python raises.
pub fn measured_record_copy_inline(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if !indexed_copy_registers(rows).ok()? {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if has(r"\b(?:asm|__asm|__asm__)\b", part.body()) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut declarations: Vec<(Text, &str)> = vec![];
    let mut begin = part.opening + 1;
    let decl = cs(r"\s*(?:void\s*\*\s*([A-Za-z_]\w*)|f32\s+([A-Za-z_]\w*)\s*\[\s*3\s*\])\s*;");
    for end in declaration_ends(&part) {
        let seg: &[char] = if begin <= end { &clean[begin..end] } else { &[] };
        if let Some(m) = fullmatch(&[&decl], 0, seg) {
            let (n, kind) = match grp(seg, &m, 1) {
                Some(p) if !p.is_empty() => (p.to_vec(), "pointer"),
                _ => (grp(seg, &m, 2).unwrap().to_vec(), "array"),
            };
            declarations.retain(|d| d.0 != n);
            declarations.push((n, kind));
        }
        begin = end;
    }
    let kind_of = |n: &Text| declarations.iter().find(|d| &d.0 == n).map(|d| d.1);
    let mut macro_text = blank(header);
    macro_text.push('\n');
    macro_text.extend_from_slice(clean);
    let mut flat: Text = vec![];
    let mut i = 0;
    while i < macro_text.len() {
        if macro_text[i] == '\\' && macro_text.get(i + 1) == Some(&'\n') {
            flat.push(' ');
            i += 2;
        } else {
            flat.push(macro_text[i]);
            i += 1;
        }
    }
    let macros: Vec<Text> = re_m(r"^[ \t]*#\s*(?:define|undef)\s+([^\n]+)")
        .find_all(&flat)
        .iter()
        .map(|m| flat[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let copy = re_m(
        r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*([^;{}\n]+);[ \t]*\n[ \t]*\*\s*\(\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*=\s*\*\s*\(\s*\(\s*\4\s*\*\s*\)\s*\2\s*\)\s*;",
    );
    let mut out = vec![];
    for hit in finditer(&copy, clean, part.opening + 1, part.end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let g = |n: usize| grp(clean, &hit, n).unwrap().to_vec();
        let (indent, local, address, record, array) = (g(1), g(2), g(3), g(4), g(5));
        if kind_of(&local) != Some("pointer") || kind_of(&array) != Some("array") {
            continue;
        }
        let prefix = rstrip(&clean[part.opening + 1..s]);
        if !matches!(prefix.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        if !has(r"\+.*\*|\*.*\+", &address) {
            continue;
        }
        let l = st(&local);
        let body = part.body();
        if re(&format!(r"\b{l}\b")).find_all(body).len() != 3 {
            continue;
        }
        let shadow = format!(r"\b[A-Za-z_]\w*(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,\[])", st(&array));
        if re(&shadow).find_all(body).len() != 1 {
            continue;
        }
        let wanted: BTreeSet<String> = [st(&local), st(&array), st(&record), "f32".to_string()].into_iter().collect();
        if macros.iter().any(|m| re(r"[A-Za-z_]\w*").find_all(m).iter().any(|x| wanted.contains(&st(&m[x[0].unwrap()..x[1].unwrap()])))) {
            continue;
        }
        if clean[s..e] != source[s..e] {
            continue;
        }
        let mut r = indent;
        r.extend(cs(&format!("*(({} *) {}) = *(({} *) (void *)(", st(&record), st(&array), st(&record))));
        r.extend_from_slice(&address);
        r.extend(cs("));"));
        out.push((cs(FAMILY), edit(source, &[(s, e, r)])));
    }
    out.truncate(3);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_inline_repairs.variants" => {
            let limit = a.get(2).map_or(8, |l| int(l));
            if limit < 0 {
                return None;
            }
            Some(list(&variants(&text(a[0]), &text(a[1]), limit as usize), |(f, t)| tuple(&[s(f), s(t)])))
        }
        "local_inline_repairs.measured_record_copy_inline" => {
            let rows: Vec<Row> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let header = a.get(3).map_or(vec![], |h| text(h));
            measured_record_copy_inline(&text(a[0]), &text(a[1]), &rows, &header).map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inlined(body: &str) -> Vec<String> {
        let source = cs(&format!("extern s32 T[];\ns32 f(s32 *p, s32 *o) {{\n    s32 cur;\n    cur = *p;\n    if (T[cur + 1] == -1) {{ return 0; }}\n{body}}}\n"));
        variants(&source, &cs("f"), 8).iter().map(|v| st(&v.1)).collect()
    }

    #[test]
    fn a_value_read_through_a_pointer_is_not_read_again_after_a_store_through_it() {
        for store in ["*p = cur + 1;", "*p += 1;", "(*p)++;", "++*p;", "p[0] = 3;", "*(s32 *) ((s8 *) p) = 2;", "M2C_FIELD(p, s32 *, 0) = 2;", "p->n = 2;", "bump(p);", "while (o[0]) { *p = 1; }"] {
            let made = inlined(&format!("    {store}\n    return T[cur + 1];\n"));
            assert!(made.iter().all(|t| t.contains("return T[cur + 1];")), "{store}: {made:#?}");
        }
        // no store, one through another pointer, a call given the value, and stores that don't lead to the read
        for store in ["", "*o = 3;", "bump(*p);", "if (o) { *p = 1; return 2; }", "if (o) { *p = 1; } else"] {
            let made = inlined(&format!("    {store}\n    return T[cur + 1];\n"));
            assert!(made.iter().any(|t| t.contains("return T[(*p) + 1];")), "{store}: {made:#?}");
        }
    }

    #[test]
    fn a_store_later_in_a_loop_around_the_read_counts() {
        let made = inlined("    while (o[0]) { o[1] = T[cur + 1]; *p = 3; }\n");
        assert!(made.iter().all(|t| t.contains("o[1] = T[cur + 1];")), "{made:#?}");
    }

    #[test]
    fn a_store_to_another_member_does_not_count() {
        let run = |store: &str| {
            let source = cs(&format!("void f(Rec *p) {{\n    s32 cur;\n    cur = p->n;\n    g(cur);\n    {store}\n    h(cur);\n}}\n"));
            variants(&source, &cs("f"), 8).iter().any(|v| st(&v.1).contains("h((p->n));"))
        };
        assert!(run("p->m = 1;") && run("p[2] = z;") == false && !run("p->n = 1;") && !run("*p = z;"));
    }

    #[test]
    fn a_volatile_read_is_not_made_again() {
        let source = |ty: &str| cs(&format!("extern {ty} D_03000B38;\nvoid f(void) {{\n    u8 cur = D_03000B38;\n    if (cur == 0)\n        g(cur);\n}}\n"));
        assert_eq!(variants(&source("u8"), &cs("f"), 8).len(), 3);
        for ty in ["volatile u8", "vu8", "u8 volatile"] {
            assert!(variants(&source(ty), &cs("f"), 8).is_empty(), "{ty}");
        }
        let register = cs("#define KEYS (*(vu16 *)0x04000130)\nvoid f(void) {\n    u16 k = KEYS;\n    g(k);\n    h(k);\n}\n");
        assert!(variants(&register, &cs("f"), 8).is_empty());
    }

    #[test]
    fn every_use_is_offered_when_there_are_more_uses_than_the_limit() {
        let uses: String = (0..9).map(|n| format!("    g(p + {n});\n")).collect();
        let source = cs(&format!("void f(s32 *q) {{\n    s32 *p;\n    p = q + 4;\n{uses}}}\n"));
        let got = variants(&source, &cs("f"), 8);
        assert!(got.iter().any(|(_, t)| st(t).matches("(q + 4)").count() == 9));
    }
}
