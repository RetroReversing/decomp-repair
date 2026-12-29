//! pointer_walk_to_index.py: a loop that steps a record pointer beside a counter, written as the counter indexing the base (and
//! the reverse). Complete; `Err` (answered `ni`) where the Python raises (`int(k, 0)` of a suffixed or zero-padded step, a scan
//! past the text, `declare` finding no place).
use super::c_scan::{close as c_close, enclosing_block};
use super::csource::blank;
use super::hand_found_support::{declare, declaring, fresh, local_type};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::{grp, int0, rstrip, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "pointer_walk_to_index";
const REVERSE_FAMILY: &str = "index_to_pointer_walk";
const MAX_CHILDREN: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn sx(t: &[char]) -> String {
    t.iter().collect()
}
fn size_of(base: &str) -> Option<usize> {
    Some(match base {
        "s8" | "u8" | "char" | "void" | "M2C_UNK" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "f32" | "int" | "float" | "unsigned" => 4,
        "f64" => 8,
        _ => return None,
    })
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
/// `c_scan.close(clean, opening, left, right)` as the Python callers use it: the index of the closing bracket or -1.
fn close_at(clean: &[char], opening: usize, left: char, right: char) -> R<isize> {
    c_close(clean, opening as isize, &[left], &[right]).ok_or(())
}

fn stride(kind: &[char], text: &[char]) -> Option<usize> {
    let hit = full(&format!(r"(?:(?:const|volatile)\s+)*({IDENT})\s*\*"), strip(kind))?;
    let k = strip(kind);
    let mut base = sx(grp(k, &hit, 1).unwrap());
    if base == "M2C_UNK" {
        if let Some(alias) = re_m(&format!(r"^[ \t]*typedef[ \t]+({IDENT})[ \t]+M2C_UNK[ \t]*;")).search(text, 0) {
            base = sx(grp(text, &alias, 1).unwrap());
        }
    }
    size_of(&base)
}

fn field_macros(source: &[char], header: &[char]) -> Vec<Text> {
    let r = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\([ \t]*({IDENT})[ \t]*,[ \t]*({IDENT})[ \t]*,[ \t]*({IDENT})[ \t]*\)[ \t]*\(\*\([ \t]*\3[ \t]*\)\(\(s8 \*\)[ \t]*\(?[ \t]*\2[ \t]*\)?[ \t]*\+[ \t]*\(?[ \t]*\4[ \t]*\)?\)\)"
    ));
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    let mut out = vec![cs("M2C_FIELD")];
    for m in r.find_all(&text) {
        let n = grp(&text, &m, 1).unwrap().to_vec();
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn dereference(before: &[char]) -> bool {
    let before = rstrip(before);
    match before.last() {
        None => true,
        Some(c) => "=(,;{}!&|<>+-*/%?:".contains(*c) && !(before.ends_with(&['+', '+']) || before.ends_with(&['-', '-'])),
    }
}

fn arguments(clean: &[char], opening: usize) -> R<(Option<Vec<(usize, usize)>>, isize)> {
    let end = close_at(clean, opening, '(', ')')?;
    if end < 0 {
        return Ok((None, -1));
    }
    let end = end as usize;
    let (mut spans, mut depth, mut start) = (vec![], 0i64, opening + 1);
    for i in opening + 1..end {
        let c = clean[i];
        depth += "([{".contains(c) as i64;
        depth -= ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            spans.push((start, i));
            start = i + 1;
        }
    }
    spans.push((start, end));
    Ok((Some(spans), end as isize))
}

fn loop_body(clean: &[char], opening: usize, lo: usize) -> bool {
    let before = rstrip(&clean[lo..opening]);
    if re(r"(?<![\w.])do$").search(before, 0).is_some() {
        return true;
    }
    if before.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i64;
    for i in (0..before.len()).rev() {
        depth += (before[i] == ')') as i64;
        depth -= (before[i] == '(') as i64;
        if depth == 0 {
            return re(r"(?<![\w.])(?:for|while)\s*$").search(&before[..i], 0).is_some();
        }
    }
    false
}

fn pointer_type(part: &View, name: &[char]) -> Option<Text> {
    if let Some(kind) = local_type(part, name).filter(|k| !k.is_empty()) {
        return Some(kind);
    }
    let head = &part.clean[..part.opening];
    let from = head.iter().rposition(|&c| c == '(').unwrap_or(head.len().saturating_sub(1));
    let r = re(&format!(r"[(,]\s*((?:(?:const|volatile)\s+)*{IDENT}\s*\*+)\s*{}\s*[,)]", esc(name)));
    let seg = &head[from..];
    let hit = r.search(seg, 0)?;
    let t = grp(seg, &hit, 1).unwrap();
    let mut out = vec![];
    let mut ws = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !ws {
                out.push(' ');
            }
            ws = true;
        } else {
            out.push(c);
            ws = false;
        }
    }
    Some(out)
}

/// Is the statement starting at `at` the operand of a cast written before it, `(s8 *)p += 2;`? That cast makes the step a
/// byte step on a pointer of another type (m2c writes it, and GCC 2.7.2 accepts it), so the name's own type is not the stride
/// and a step cut at the name would leave the cast in front of the next statement.
pub fn follows_pointer_cast(clean: &[char], at: usize) -> bool {
    let Some(close) = clean[..at].iter().rposition(|c| !c.is_whitespace()) else { return false };
    if clean[close] != ')' {
        return false;
    }
    let mut depth = 0usize;
    for i in (0..=close).rev() {
        match clean[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    let inside: String = clean[i + 1..close].iter().collect();
                    // a cast to a pointer type, not a condition: nothing but a type's words and stars
                    let inside = inside.trim();
                    return inside.ends_with('*') && inside.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '*' || c.is_whitespace());
                }
            }
            _ => {}
        }
    }
    false
}

/// Does the statement starting at `at` begin its own statement (after `;`, `{` or `}`, or at the start)? A step after `*`
/// (`*p += 1;` steps the value), after `)` (`if (x) p += 1;` steps only sometimes, `(s8 *)p += 2;` in bytes) or after `else`
/// is not the unconditional step of the pointer or counter itself.
pub fn starts_statement(clean: &[char], at: usize) -> bool {
    match clean[..at].iter().rposition(|c| !c.is_whitespace()) {
        None => true,
        Some(i) => matches!(clean[i], ';' | '{' | '}'),
    }
}

fn counter_steps(clean: &[char], lo: usize, hi: usize) -> Vec<(Text, usize, usize)> {
    let seg = &clean[lo..hi];
    re(&format!(r"(?<![\w.>])({IDENT})\s*(?:\+=\s*1|\+\+|=\s*\1\s*\+\s*1)\s*;"))
        .find_all(seg)
        .iter()
        .filter(|m| starts_statement(seg, m[0].unwrap()) && !follows_pointer_cast(seg, m[0].unwrap()))
        .map(|m| (grp(seg, m, 1).unwrap().to_vec(), lo + m[0].unwrap(), lo + m[1].unwrap()))
        .collect()
}

fn pointer_steps(clean: &[char], lo: usize, hi: usize) -> R<Vec<(Text, u128, usize, usize)>> {
    let seg = &clean[lo..hi];
    let r = re(&format!(r"(?<![\w.>])({IDENT})\s*(?:\+=\s*({NUMBER})|=\s*\1\s*\+\s*({NUMBER})|(\+\+))\s*;"));
    let mut out = vec![];
    for m in r.find_all(seg) {
        if !starts_statement(seg, m[0].unwrap()) || follows_pointer_cast(seg, m[0].unwrap()) {
            continue;
        }
        let k = if m[8].is_some() {
            1
        } else {
            let t = grp(seg, &m, 2).or_else(|| grp(seg, &m, 3)).unwrap();
            // NUMBER takes C's integer suffixes (`0x800u`), which int0 (Python's `int(t, 0)`) refuses: a single
            // `bias += 0x800u;` anywhere in the function made the whole module answer `ni` (and, before the port,
            // raised out of the draft pass on a 1,000-instruction N64 function). The suffix never changes the step.
            let end = t.iter().rposition(|c| !matches!(c, 'u' | 'U' | 'l' | 'L')).map_or(0, |p| p + 1);
            int0(&t[..end])?.ok_or(())?
        };
        out.push((grp(seg, &m, 1).unwrap().to_vec(), k, lo + m[0].unwrap(), lo + m[1].unwrap()));
    }
    Ok(out)
}

fn depth_one(clean: &[char], lo: usize, at: usize) -> bool {
    clean[lo..at].iter().filter(|&&c| c == '{').count() == clean[lo..at].iter().filter(|&&c| c == '}').count()
}

fn line_of(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let a = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let b = match source[end..].iter().position(|&c| c == '\n') {
        Some(p) => end + p + 1,
        None => source.len(),
    };
    if strip(&source[a..start]).is_empty() && strip(&source[end..b]).is_empty() { (a, b) } else { (start, end) }
}

fn plan(source: &[char], part: &View, macros: &[Text], step: &(Text, u128, usize, usize), counters: &[(Text, usize, usize)], mv: bool, header: &[char]) -> R<Option<Vec<Edit>>> {
    let (p, k, s_start, s_end) = (&step.0, step.1, step.2, step.3);
    let clean = &part.clean;
    let opening = enclosing_block(clean, s_start as isize, part.opening as isize + 1).ok_or(())?;
    if opening < 0 {
        return Ok(None);
    }
    let opening = opening as usize;
    let ending = close_at(clean, opening, '{', '}')?;
    if ending < 0 {
        return Ok(None);
    }
    let ending = ending as usize;
    if !loop_body(clean, opening, part.opening) || !depth_one(clean, opening + 1, s_start) {
        return Ok(None);
    }
    let body = &clean[opening + 1..ending];
    if re(r"(?<![\w.])(?:continue|goto)\b").search(body, 0).is_some() || re_m(r"^\s*\w+\s*:(?!:)").search(body, 0).is_some() {
        return Ok(None);
    }
    let kind = pointer_type(part, p);
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let stride_n = kind.as_ref().and_then(|k| stride(k, &context));
    let typed = stride_n.is_none()
        && k == 1
        && kind.as_ref().is_some_and(|kd| !kd.is_empty() && full(&format!(r"(?:struct\s+)?{IDENT}\s*\*"), strip(kd)).is_some());
    if stride_n.is_none() && !typed {
        return Ok(None);
    }
    let mut chosen: Option<(Text, usize, usize)> = None;
    for (n, c_start, c_end) in counters {
        if opening < *c_start && *c_start < ending && depth_one(clean, opening + 1, *c_start) && n != p {
            let ne = esc(n);
            if re(&format!(r"(?<![\w.>]){ne}\s*(?:\+=|\+\+|=\s*{ne}\s*\+)")).find_all(body).len() != 1 {
                continue;
            }
            let region = &clean[part.opening..opening];
            let inits: Vec<Text> = re(&format!(r"(?<![\w.>]){ne}\s*=\s*([^;=]+?)\s*;")).find_all(region).iter().map(|m| grp(region, m, 1).unwrap().to_vec()).collect();
            if let Some(last) = inits.last() {
                if full(r"0[uUlL]*", last).is_some() && re(&format!(r"(?<![\w.>]){ne}\s*=(?!=)")).search(body, 0).is_none() {
                    chosen = Some((n.clone(), *c_start, *c_end));
                    break;
                }
            }
        }
    }
    let Some((n, mut c_start, c_end)) = chosen else { return Ok(None) };
    let rest = slice(clean, ending + 1, part.end);
    if let Some(later) = re(&format!(r"(?<![\w.>]){}\b(\s*=(?!=))?", esc(p))).search(rest, 0) {
        if later[2].is_none() {
            return Ok(None);
        }
    }
    let (la, lb) = line_of(source, s_start, s_end);
    let mut edits: Vec<Edit> = vec![(la, lb, vec![])];
    if mv {
        let mut elsewhere = clean[opening + 1..c_start].to_vec();
        elsewhere.push(' ');
        elsewhere.extend_from_slice(&clean[c_end..ending]);
        let end_line = source[..ending].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if re(&format!(r"(?<![\w.>]){}\b", esc(&n))).search(&elsewhere, 0).is_some() || !strip(&source[end_line..ending]).is_empty() || ending < s_end {
            return Ok(None);
        }
        let pl = source[..c_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let pad: Text = source[pl..c_start].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let (ca, cb) = line_of(source, c_start, c_end);
        let mut moved = pad;
        moved.extend_from_slice(&source[c_start..c_end]);
        moved.push('\n');
        edits.push((ca, cb, vec![]));
        edits.push((end_line, end_line, moved));
        c_start = ending;
    }
    let pe = esc(p);
    let ident_before_paren = re(&format!(r"(?<![\w.>])({IDENT})\s*$"));
    for m in re(&format!(r"(?<![\w.>]){pe}\b")).find_all(body) {
        let at = opening + 1 + m[0].unwrap();
        if s_start <= at && at < s_end {
            continue;
        }
        let after: &[char] = {
            let t = &clean[at + p.len()..];
            &t[t.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(t.len())..]
        };
        let before = rstrip(&clean[..at]);
        let moved = (at > s_start) as i32 - (at > c_start) as i32;
        let index: Text = if moved == 0 { n.clone() } else { cs(&format!("({} {} 1)", sx(&n), if moved > 0 { "+" } else { "-" })) };
        if typed {
            if after.starts_with(&['-', '>']) {
                let arrow = (at..clean.len() - 1).find(|&i| clean[i] == '-' && clean[i + 1] == '>').ok_or(())?;
                let mut r = p.clone();
                r.push('[');
                r.extend_from_slice(&index);
                r.extend(cs("]."));
                edits.push((at, arrow + 2, r));
            } else if before.last() == Some(&'*') && dereference(&before[..before.len() - 1]) {
                let mut r = p.clone();
                r.push('[');
                r.extend_from_slice(&index);
                r.push(']');
                edits.push((before.len() - 1, at + p.len(), r));
            } else {
                return Ok(None);
            }
            continue;
        }
        let paren: isize = if before.last() == Some(&'(') { before.iter().rposition(|&c| c == '(').map_or(-1, |q| q as isize) } else { -1 };
        let call = if paren >= 0 { ident_before_paren.search(&clean[..paren as usize], 0) } else { None };
        let Some(call) = call else { return Ok(None) };
        let callee = grp(&clean[..paren as usize], &call, 1).unwrap().to_vec();
        if !macros.contains(&callee) {
            return Ok(None);
        }
        let (spans, _) = arguments(clean, paren as usize)?;
        let Some(spans) = spans else { return Ok(None) };
        if spans.len() != 3 || strip(&clean[spans[0].0..spans[0].1]) != &p[..] {
            return Ok(None);
        }
        let offset = spans[2];
        let text = strip(&clean[offset.0..offset.1]).to_vec();
        let bytes = stride_n.unwrap() as u128 * k;
        let term = if bytes > 9 { format!("{} * 0x{:X}", sx(&index), bytes) } else { format!("{} * {}", sx(&index), bytes) };
        let repl = if text == cs("0") {
            format!(" {term}")
        } else if text.first() == Some(&'-') {
            format!(" {term} - {}", sx(strip(&text[1..])))
        } else {
            format!(" {term} + {}", sx(&text))
        };
        edits.push((offset.0, offset.1, cs(&repl)));
    }
    Ok(if edits.len() > 1 + 2 * mv as usize { Some(edits) } else { None })
}

fn forward(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let macros = field_macros(source, header);
    let counters = counter_steps(&part.clean, part.opening, part.end);
    let mut out = vec![];
    for step in pointer_steps(&part.clean, part.opening, part.end)? {
        for mv in [false, true] {
            if let Some(edits) = plan(source, &part, &macros, &step, &counters, mv, header)? {
                out.push((FAMILY.to_string(), edit(source, &edits)));
            }
        }
    }
    Ok(out)
}

fn every_walk(source: &[char], name: &[char], header: &[char], first: bool) -> R<Vec<(String, Text)>> {
    let (mut text, mut taken) = (source.to_vec(), 0);
    while first && taken < 12 {
        let Some(part) = view(&text, name) else { break };
        let macros = field_macros(&text, header);
        let counters = counter_steps(&part.clean, part.opening, part.end);
        let mut progressed = false;
        for step in pointer_steps(&part.clean, part.opening, part.end)? {
            if let Some(edits) = plan(&text, &part, &macros, &step, &counters, false, header)? {
                text = edit(&text, &edits);
                taken += 1;
                progressed = true;
                break;
            }
        }
        if !progressed {
            break;
        }
    }
    Ok(if taken > 1 { vec![(FAMILY.to_string(), text)] } else { vec![] })
}

fn element_type(source: &[char], part: &View, x: &[char]) -> Option<Text> {
    let pattern = re(&format!(r"(?:^|[\s(,;]|extern\s)((?:struct\s+)?{IDENT})\s*(\*)?\s*{}\s*(\[[^\]]*\])?\s*[;,)=]", esc(x)));
    let texts = [part.clean[..part.opening].to_vec(), part.clean[part.opening..part.end].to_vec(), blank(source)];
    for text in &texts {
        for m in pattern.find_all(text) {
            let kind = grp(text, &m, 1).unwrap();
            let k = sx(kind);
            if ["return", "else", "sizeof"].contains(&k.as_str()) || (m[4].is_none() && m[6].is_none()) || size_of(&k).is_some() || k == "void" {
                continue;
            }
            return Some(kind.to_vec());
        }
    }
    None
}

fn reverse(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let taken: BTreeSet<Text> = re(IDENT).find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let taken: Vec<Text> = taken.into_iter().collect();
    let for_re = re(&format!(
        r"(?<![\w.])for\s*\(\s*({IDENT})\s*=\s*([^;{{}}]+?)\s*;\s*([^;{{}}]+?)\s*;\s*(\1\s*\+\+|\+\+\s*\1|\1\s*\+=\s*1)\s*\)\s*\{{"
    ));
    let mut out = vec![];
    for lp in finditer(&for_re, clean, part.opening, part.end) {
        let opening = lp[1].unwrap() - 1;
        let ending = close_at(clean, opening, '{', '}')?;
        let (i, init) = (grp(clean, &lp, 1).unwrap().to_vec(), grp(clean, &lp, 2).unwrap().to_vec());
        if ending < 0 {
            continue;
        }
        let body = &clean[opening + 1..ending as usize];
        let ie = esc(&i);
        if re(&format!(r"(?<![\w.>])(?:{ie}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{ie}\b|{ie}\s*(?:\+\+|--)|(?&)\s*{ie}\b)")).search(body, 0).is_some() {
            continue;
        }
        let mut indexed: Vec<Text> = re(&format!(r"(?<![\w.>])({IDENT})\s*\[\s*{ie}\s*\]")).find_all(body).iter().map(|m| grp(body, m, 1).unwrap().to_vec()).collect();
        indexed.sort();
        indexed.dedup();
        for x in indexed {
            let xe = esc(&x);
            if x == cs("D") || x == i || re(&format!(r"(?<![\w.>]){xe}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{xe}\b|{xe}\s*(?:\+\+|--)|(?&)\s*{xe}\b(?!\s*\[)")).search(body, 0).is_some() {
                continue;
            }
            let kind = element_type(source, &part, &x);
            let head = &clean[..part.opening];
            let local = local_type(&part, &x).is_some() || re(&format!(r"[(,]\s*[\w\s*]*\b{xe}\s*[,)]")).search(head, 0).is_some();
            let stripped = {
                let kw = re(r"\b(?:if|while|for|switch|sizeof)\b");
                let (mut o, mut last) = (vec![], 0);
                for m in kw.find_all(body) {
                    o.extend_from_slice(&body[last..m[0].unwrap()]);
                    last = m[1].unwrap();
                }
                o.extend_from_slice(&body[last..]);
                o
            };
            let Some(kind) = kind else { continue };
            if !local && re(&format!(r"(?<![\w.>]){IDENT}\s*\(")).search(&stripped, 0).is_some() {
                continue;
            }
            let cursor = fresh(&cs("cur"), &taken, &x);
            let sub = {
                let r = re(&format!(r"(?<![\w.>]){xe}\s*\[\s*{ie}\s*\]"));
                let (mut o, mut last) = (vec![], 0);
                for m in r.find_all(body) {
                    o.extend_from_slice(&body[last..m[0].unwrap()]);
                    o.push(' ');
                    last = m[1].unwrap();
                }
                o.extend_from_slice(&body[last..]);
                o
            };
            if re(&format!(r"(?<![\w.>]){ie}\b(?!\s*\])")).search(&sub, 0).is_some() || re(&format!(r"(?<![\w.>])(?!{xe}\b){IDENT}\s*\[\s*{ie}\s*\]")).search(body, 0).is_some() {
                continue;
            }
            let mut edits: Vec<Edit> = vec![];
            for m in re(&format!(r"(?<![\w.>]){xe}\s*\[\s*{ie}\s*\](\s*\.)?")).find_all(body) {
                let a = opening + 1 + m[0].unwrap();
                let mut r = vec![];
                if m[2].is_some() {
                    r.extend_from_slice(&cursor);
                    r.extend(cs("->"));
                } else {
                    r.extend(cs("(*"));
                    r.extend_from_slice(&cursor);
                    r.push(')');
                }
                edits.push((a, opening + 1 + m[1].unwrap(), r));
            }
            let init_s = strip(&init);
            let pointer: Text = if full(r"0[uUlL]*", init_s).is_some() {
                x.clone()
            } else {
                let mut r = cs("&");
                r.extend_from_slice(&x);
                r.push('[');
                r.extend_from_slice(init_s);
                r.push(']');
                r
            };
            let ls = source[..lp[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let pad: Text = source[ls..lp[0].unwrap()].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut head_text = cursor.clone();
            head_text.extend(cs(" = "));
            head_text.extend_from_slice(&pointer);
            head_text.extend(cs(";\n"));
            head_text.extend_from_slice(&pad);
            edits.push((lp[0].unwrap(), lp[0].unwrap(), head_text));
            let step_t = strip(grp(clean, &lp, 4).unwrap());
            let mut r = step_t.to_vec();
            r.extend(cs(", "));
            r.extend_from_slice(&cursor);
            r.extend(cs("++"));
            edits.push((lp[8].unwrap(), lp[9].unwrap(), r));
            let mut kind_ptr = kind.clone();
            kind_ptr.extend(cs(" *"));
            edits.push(declare(source, &part, &[declaring(&kind_ptr, &cursor)]).ok_or(())?);
            out.push((REVERSE_FAMILY.to_string(), edit(source, &edits)));
        }
    }
    Ok(out)
}

/// A `do` loop with no counter, bounded by the cursor itself (`while ((s32) p < (s32) (&G + N))`), with byte offsets
/// stepped beside it that reach other globals: a counted loop, `(&G)[i]` and `((T *) &B)[i]`.
fn bounded_walk(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let cast = r"(?:\(\s*(?:s32|u32|int)\s*\)\s*)?";
    let tail = re(&format!(r"\A\s*while\s*\(\s*{cast}({IDENT})\s*<\s*{cast}\(\s*&\s*({IDENT})\s*\+\s*([1-9]\d*|0[xX][0-9a-fA-F]+)\s*\)\s*\)\s*;"));
    for lp in finditer(&re(r"(?<![\w.])do\s*\{"), clean, part.opening, part.end) {
        let opening = lp[1].unwrap() - 1;
        let ending = close_at(clean, opening, '{', '}')?;
        if ending < 0 {
            continue;
        }
        let ending = ending as usize;
        let after = &clean[ending + 1..part.end];
        let Some(t) = tail.match_at(after, 0) else { continue };
        let (p, g, n) = (grp(after, &t, 1).unwrap().to_vec(), grp(after, &t, 2).unwrap().to_vec(), grp(after, &t, 3).unwrap().to_vec());
        let loop_end = ending + 1 + t[1].unwrap();
        let body = &clean[opening + 1..ending];
        if re(r"(?<![\w.])(?:continue|break|goto)\b").search(body, 0).is_some() {
            continue;
        }
        let Some(kind) = pointer_type(&part, &p) else { continue };
        let Some(bytes) = stride(&kind, source) else { continue };
        let pe = esc(&p);
        let before = &clean[part.opening..lp[0].unwrap()];
        let sets = re(&format!(r"(?<![\w.>]){pe}\s*=(?!=)\s*&\s*{}\s*;", esc(&g))).find_all(before);
        let Some(set) = sets.last() else { continue };
        let named = re(&format!(r"(?<![\w.>]){pe}\b"));
        if named.search(&before[set[1].unwrap()..], 0).is_some() || named.search(&clean[loop_end..part.end], 0).is_some() {
            continue;
        }
        let step = re(&format!(r"(?<![\w.>])(?:{pe}\s*\+=\s*1|\(\s*s8\s*\*\s*\)\s*{pe}\s*\+=\s*{bytes})\s*;"));
        let steps = step.find_all(body);
        let [walk] = steps.as_slice() else { continue };
        if !depth_one(clean, opening + 1, opening + 1 + walk[0].unwrap()) {
            continue;
        }
        let mut cuts = vec![walk.clone()];
        // byte offsets that move an element at a time beside the cursor
        let mut offsets: Vec<(Text, (usize, usize))> = vec![];
        for m in re(&format!(r"(?<![\w.>])({IDENT})\s*\+=\s*{bytes}\s*;")).find_all(body) {
            let q = grp(body, &m, 1).unwrap().to_vec();
            if q == p || !depth_one(clean, opening + 1, opening + 1 + m[0].unwrap()) || !starts_statement(body, m[0].unwrap()) {
                continue;
            }
            let zero = re(&format!(r"(?<![\w.>]){}\s*=\s*0\s*;", esc(&q))).find_all(before);
            let Some(z) = zero.last() else { continue };
            offsets.push((q, (part.opening + z[0].unwrap(), part.opening + z[1].unwrap())));
            cuts.push(m.clone());
        }
        let taken: BTreeSet<Text> = re(IDENT).find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let taken: Vec<Text> = taken.into_iter().collect();
        let i = sx(&fresh(&cs("i"), &taken, &[]));
        let element = format!("(&{})[{i}]", sx(&g));
        let inside = |at: usize| cuts.iter().any(|c| c[0].unwrap() <= at && at < c[1].unwrap());
        let mut inner: Vec<Edit> = cuts.iter().map(|c| { let (a, b) = line_of(source, opening + 1 + c[0].unwrap(), opening + 1 + c[1].unwrap()); (a, b, vec![]) }).collect();
        let mut lost = false;
        for m in named.find_all(body) {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            if inside(a) {
                continue;
            }
            let at = opening + 1 + a;
            let prefix = rstrip(&clean[..at]);
            let rest = &body[b..];
            if prefix.last() == Some(&'*') && dereference(&prefix[..prefix.len() - 1]) {
                inner.push((prefix.len() - 1, opening + 1 + b, cs(&element)));
            } else if let Some(arrow) = re(r"\s*->").match_at(rest, 0) {
                inner.push((at, opening + 1 + b + arrow[1].unwrap(), cs(&format!("{element}."))));
            } else if re(r"\s*(?:=(?!=)|\[|\+\+|--|[-+]=)").match_at(rest, 0).is_some() || prefix.last() == Some(&'&') {
                lost = true;
            } else {
                inner.push((at, opening + 1 + b, cs(&format!("(&{} + {i})", sx(&g)))));
            }
        }
        for (q, _) in &offsets {
            let qe = esc(q);
            let through = re(&format!(r"\*\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*\(\s*s8\s*\*\s*\)\s*&\s*({IDENT})\s*\+\s*{qe}\s*\)"));
            let hits = through.find_all(body);
            let uses = re(&format!(r"(?<![\w.>]){qe}\b")).find_all(body).iter().filter(|m| !inside(m[0].unwrap())).count();
            if uses != hits.len() || re(&format!(r"(?<![\w.>]){qe}\b")).search(&clean[loop_end..part.end], 0).is_some() {
                lost = true;
                break;
            }
            for h in hits {
                let (ty, sym) = (sx(grp(body, &h, 1).unwrap()), sx(grp(body, &h, 2).unwrap()));
                if size_of(&ty) != Some(bytes) {
                    lost = true;
                }
                inner.push((opening + 1 + h[0].unwrap(), opening + 1 + h[1].unwrap(), cs(&format!("(({ty} *)&{sym})[{i}]"))));
            }
        }
        if lost {
            continue;
        }
        inner.sort_by_key(|e| (e.0, e.1));
        let relative: Vec<Edit> = inner.into_iter().map(|(a, b, r)| (a - opening - 1, b - opening - 1, r)).collect();
        let body_text = sx(&edit(&source[opening + 1..ending], &relative));
        let n = sx(&n);
        // the settings of the cursor and its offsets go, and so do their declarations once nothing names them
        let mut gone = vec![(part.opening + set[0].unwrap(), part.opening + set[1].unwrap())];
        gone.extend(offsets.iter().map(|o| o.1));
        let Some(declaration) = declare(source, &part, &[declaring(&cs("s32"), &cs(&i))]) else { continue };
        for whole in [true, false] {
            let text = if whole {
                format!("for ({i} = 0; {i} < {n}; {i}++) {{{body_text}}}")
            } else {
                format!("{i} = 0;\n    do {{{body_text}    {i}++;\n    }} while ({i} < {n});")
            };
            let mut edits: Vec<Edit> = gone.iter().map(|&(a, b)| { let (a, b) = line_of(source, a, b); (a, b, vec![]) }).collect();
            edits.push((lp[0].unwrap(), loop_end, cs(&text)));
            edits.push(declaration.clone());
            edits.sort_by_key(|e| (e.0, e.1));
            let mut child = edit(source, &edits);
            for name_ in std::iter::once(&p).chain(offsets.iter().map(|o| &o.0)) {
                let ne = esc(name_);
                if re(&format!(r"(?<![\w.>]){ne}\b")).find_all(&child).len() == 1 {
                    let line = re_m(&format!(r"^[ \t]*{IDENT}[ \t]*\**[ \t]*{ne}[ \t]*;[ \t]*\n"));
                    if let Some(m) = line.search(&child, 0) {
                        child = edit(&child, &[(m[0].unwrap(), m[1].unwrap(), vec![])]);
                    }
                }
            }
            out.push((FAMILY.to_string(), child));
        }
    }
    Ok(out)
}

/// `variants(source, name, header='')`: `[(family, new_source)]`.
/// A byte cursor that only reads the elements of a typed pointer, stepped beside a counter to a constant:
/// `c = base; i = 0; do { .. *(f32 *)c ..; i += 1; c += 4; } while (i != 3);` -> `for (i = 0; i < 3; i++) { .. base[i] .. }`.
/// Case: an IDO 7.1 N64 sign mask over a plane normal.
fn byte_cursor(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let looped = re(r"(?<![\w.>])do\s*\{(?P<body>[^{}]*(?:\{[^{}]*\}[^{}]*)*?)\}\s*while\s*\(\s*(?P<i>[A-Za-z_]\w*)\s*(?:!=|<)\s*(?P<n>[1-9]\d*)\s*\)\s*;");
    let mut out = vec![];
    for hit in looped.find_all(region) {
        let at = |g: usize| (part.opening + hit[2 * g].unwrap(), part.opening + hit[2 * g + 1].unwrap());
        let (whole, body, i, n) = (at(0), at(1), at(2), at(3));
        let (i, n) = (sx(&clean[i.0..i.1]), sx(&clean[n.0..n.1]));
        let text = &clean[body.0..body.1];
        if re(r"\b(?:continue|break|goto|case|default)\b").search(text, 0).is_some() {
            continue;
        }
        // the two steps end the body, in either order
        let counter = format!(r"{i}\s*(?:\+\+|\+=\s*1|=\s*{i}\s*\+\s*1)\s*;");
        let cursor = r"([A-Za-z_]\w*)\s*(?:\+=\s*(\d+)|=\s*\1\s*\+\s*(\d+))\s*;";
        let ends = [format!(r"{counter}\s*{cursor}\s*$"), format!(r"{cursor}\s*{counter}\s*$")];
        let Some((found, m)) = ends.iter().find_map(|e| re(e).search(text, 0).map(|m| (m[0].unwrap(), m))) else { continue };
        let c = sx(grp(text, &m, 1).unwrap());
        let Some(k) = grp(text, &m, 2).or_else(|| grp(text, &m, 3)).and_then(|t| sx(t).parse::<usize>().ok()) else { continue };
        if c == i || !rstrip(&text[..found]).last().is_none_or(|x| matches!(x, ';' | '{' | '}')) {
            continue;
        }
        let kept = &text[..found];
        // the counter is only read above its step
        if re(&format!(r"(?<![\w.>]){i}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--|(?<!&)&)\s*{i}\b")).search(kept, 0).is_some() {
            continue;
        }
        let deref = re(&format!(r"\*\s*\(\s*(?P<t>[A-Za-z_]\w*)\s*\*\s*\)\s*{c}\b"));
        let reads = deref.find_all(kept);
        let word = re(&format!(r"(?<![\w.>]){c}\b"));
        if reads.is_empty() || word.find_all(kept).len() != reads.len() {
            continue;
        }
        // `c = base;` and `i = 0;` above the loop, nothing else naming the cursor but its declaration
        let above = &clean[part.opening..whole.0];
        let start = re(&format!(r"(?<![\w.>]){c}\s*=\s*([A-Za-z_]\w*)\s*;"));
        let zero = re(&format!(r"(?<![\w.>]){i}\s*=\s*0\s*;"));
        let (Some(from), Some(zeroed)) = (start.search(above, 0), zero.search(above, 0)) else { continue };
        let base = sx(grp(above, &from, 1).unwrap());
        let declared = re(&format!(r"(?<![\w.>])(?:char|u8|s8|void|f32|s32|u32|s16|u16)\s*\*\s*{c}\s*;"));
        let Some(decl) = declared.search(above, 0) else { continue };
        let all = word.find_all(region).len();
        // the declaration, the start, the reads and the step's one or two names
        let stepped = word.find_all(&text[found..]).len();
        if all != 2 + reads.len() + stepped {
            continue;
        }
        let between = &clean[part.opening + zeroed[1].unwrap()..whole.0];
        if re(&format!(r"(?<![\w.>])(?:{i}|{base})\b\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))")).search(between, 0).is_some() {
            continue;
        }
        // the base is a parameter or local of the element's type, never written
        let mut element: Option<String> = None;
        let typed = reads.iter().all(|r| {
            let t = sx(grp(kept, r, 1).unwrap());
            let same = element.get_or_insert_with(|| t.clone()) == &t;
            same && size_of(&t) == Some(k)
        });
        let Some(element) = element.filter(|_| typed) else { continue };
        let of_base = re(&format!(r"(?<![\w.>])(?:const\s+)?{element}\s*\*\s*(?:const\s+)?{base}\s*[,;)=]"));
        let written = re(&format!(r"(?<![\w.>]){base}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--|(?<!&)&)\s*{base}\b"));
        if of_base.search(clean, 0).is_none() || written.search(region, 0).is_some() {
            continue;
        }
        let mut inner = source[body.0..body.0 + found].to_vec();
        for r in reads.iter().rev() {
            inner.splice(r[0].unwrap()..r[1].unwrap(), cs(&format!("{base}[{i}]")));
        }
        let pad_at = source[..whole.0].iter().rposition(|&x| x == '\n').map_or(0, |x| x + 1);
        let pad: String = source[pad_at..whole.0].iter().take_while(|&&x| x == ' ' || x == '\t').collect();
        let loop_text = cs(&format!("for ({i} = 0; {i} < {n}; {i}++) {{{}\n{pad}}}", sx(rstrip(&inner))));
        let line = |m: &Vec<Option<usize>>| line_of(source, part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        let mut edits: Vec<Edit> = vec![(whole.0, whole.1, loop_text)];
        edits.extend([&from, &zeroed, &decl].map(|m| {
            let (a, b) = line(m);
            (a, b, vec![])
        }));
        edits.sort_by_key(|e| (e.0, e.1));
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let one = forward(source, name, header)?;
    let mut all = every_walk(source, name, header, !one.is_empty())?;
    all.extend(one);
    all.extend(bounded_walk(source, name)?);
    all.extend(byte_cursor(source, name));
    all.extend(reverse(source, name)?);
    let mut out: Vec<(String, Text)> = vec![];
    for x in all {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out.truncate(MAX_CHILDREN);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_walk_to_index.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_cursor_beside_a_counter_indexes_its_typed_base() {
        let source = "s32 f(f32 *n) {\n    char *c;\n    s32 i;\n    s32 bits;\n\n    c = n;\n    bits = 0;\n    i = 0;\n    do {\n        if (*(f32 *)c < 0.0f) {\n            bits |= 1 << i;\n        }\n        i += 1;\n        c += 4;\n    } while (i != 3);\n    return bits;\n}\n";
        let got = byte_cursor(&cs(source), &cs("f"));
        assert_eq!(got.len(), 1);
        assert_eq!(sx(&got[0].1), "s32 f(f32 *n) {\n    s32 i;\n    s32 bits;\n\n    bits = 0;\n    for (i = 0; i < 3; i++) {\n        if (n[i] < 0.0f) {\n            bits |= 1 << i;\n        }\n    }\n    return bits;\n}\n");
        // another step than the element, and a cursor read after the loop
        assert!(byte_cursor(&cs(&source.replace("c += 4", "c += 8")), &cs("f")).is_empty());
        assert!(byte_cursor(&cs(&source.replace("return bits", "return bits + *c")), &cs("f")).is_empty());
    }

    #[test]
    fn a_walk_bounded_by_its_own_cursor_is_counted() {
        let src = "void f(void) {\n    s32 *p;\n    s32 off;\n\n    p = &gA;\n    off = 0;\n    do {\n        if (*p != 0) {\n            g(*p);\n            *p = 0;\n            *(s32 *)((s8 *)&gB + off) = 0;\n        }\n        p += 1;\n        off += 4;\n    } while ((s32) p < (s32) (&gA + 2));\n}\n";
        let got: Vec<String> = variants(&cs(src), &cs("f"), &[]).unwrap().iter().map(|x| sx(&x.1)).collect();
        assert!(got[0].contains("for (i_ = 0; i_ < 2; i_++) {") && got[0].contains("((s32 *)&gB)[i_] = 0;") && got[0].contains("g((&gA)[i_]);"), "{}", got[0]);
        assert!(!got[0].contains("p += 1") && !got[0].contains("off") && !got[0].contains("*p"), "{}", got[0]);
        assert!(got[1].contains("} while (i_ < 2);"), "{}", got[1]);
        let used_later = src.replace("2));\n}", "2));\n    g(off);\n}");
        assert!(variants(&cs(&used_later), &cs("f"), &[]).unwrap().is_empty());
    }

    #[test]
    fn suffixed_integer_step_is_read() {
        // A suffixed literal in an unrelated `+=` used to make the whole module give up.
        let walk = "void f(s16 *p, s32 n) {\n    s32 i;\n    s32 bias;\n    bias = 0;\n    for (i = 0; i < n; i++) {\n        *p = 0;\n        p += 1;\n    }\n    bias += 0x800u;\n}\n";
        let plain = walk.replace("0x800u", "0x800");
        let a = variants(&cs(walk), &cs("f"), &[]).expect("suffix must not abort the module");
        let b = variants(&cs(&plain), &cs("f"), &[]).unwrap();
        assert_eq!(a.len(), b.len());
        let line = cs("x += 0x10U; y += 4ul;");
        let steps = pointer_steps(&line, 0, line.len()).unwrap();
        assert_eq!(steps.iter().map(|s| s.1).collect::<Vec<_>>(), vec![16, 4]);
    }

    #[test]
    fn a_cast_before_the_step_is_not_a_step_of_the_declared_type() {
        // m2c's `(s8 *)p += 2;` steps two bytes. Read as `p += 2` it made the uses `p[i * 2]` of the declared type and cut
        // only `p += 2;`, leaving the cast in front of the next statement (a wrong program that scored better).
        let src = "void f(void) {\n    s32 *a;\n    s32 *b;\n    s32 i;\n    i = 0;\n    a = &X;\n    b = &Y;\n    do {\n        *(u8 *)a = *(u8 *)b;\n        (s8 *)a += 2;\n        b += 26;\n        i += 1;\n    } while (i < 4);\n}\n";
        for (_, t) in variants(&cs(src), &cs("f"), &[]).unwrap_or_default() {
            let t: String = t.iter().collect();
            assert!(!t.lines().any(|l| l.trim() == "(s8 *)"), "{t}");
            assert!(t.contains("(s8 *)a += 2;"), "{t}");
        }
        let pointer = cs("x;\n(s8 *)a += 2;\nb += 26;");
        let at = |s: &str| pointer.iter().collect::<String>().find(s).unwrap();
        assert!(follows_pointer_cast(&pointer, at("a +=")));
        assert!(!follows_pointer_cast(&pointer, at("b +=")));
        let guarded = cs("if (n) p += 1;");
        assert!(!follows_pointer_cast(&guarded, 7));
    }

    #[test]
    fn only_a_statement_of_its_own_is_a_step() {
        // `*p += 1;` steps the value, `if (x) p += 1;` and `if (x) i++;` step only sometimes, `else p += 1;` likewise
        for step in ["*a += 1;", "if (n) a += 1;", "else a += 1;"] {
            let src = format!("void f(s32 *a) {{\n    s32 i;\n    i = 0;\n    do {{\n        *a = 0;\n        {step}\n        i += 1;\n    }} while (i < 4);\n}}\n");
            for (_, t) in variants(&cs(&src), &cs("f"), &[]).unwrap_or_default() {
                let t: String = t.iter().collect();
                assert!(t.contains(step), "{step}: {t}");
            }
        }
        let guarded_counter = "void f(s32 *a, s32 n) {\n    s32 i;\n    i = 0;\n    do {\n        *a = 0;\n        a += 1;\n        if (n) i++;\n    } while (i < 4);\n}\n";
        for (_, t) in variants(&cs(guarded_counter), &cs("f"), &[]).unwrap_or_default() {
            let t: String = t.iter().collect();
            assert!(t.contains("if (n) i++;"), "{t}");
        }
        let plain = cs("x;\na += 1;");
        assert!(starts_statement(&plain, 3));
        assert!(!starts_statement(&cs("*a += 1;"), 1));
        assert!(!starts_statement(&cs("if (n) a += 1;"), 7));
    }
}
