//! cursor_base_index_loop.py: a cursor stepped beside a loop counter, written as a fixed base indexed by the counter.
//! Public Python-named function: `variants(source, name, header)`. Python raises `ValueError` for a step literal such as
//! `010` (`int(text, 0)` refuses it); that is the one `Err(())` here, answered `ni` by `dispatch`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, py_int, re, rstrip, slice, slice_from, span, Edit};
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "cursor_base_index_loop";
const FOR_FAMILY: &str = "cursor_base_index_for";
const MAX_CHILDREN: usize = 6;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn esc(name: &[char]) -> String {
    escape(name).iter().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn step_q() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])({IDENT})\s*\+=\s*(0[xX][0-9a-fA-F]+|\d+)\s*;"))
}

fn increment_re(counter: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:\+\+\s*{counter}|(?<![\w.>]){counter}\s*\+\+|(?<![\w.>]){counter}\s*\+=\s*1)\s*;"))
}

fn balanced(body: &[char], at: usize) -> bool {
    let before = &body[..at];
    before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count()
}

struct Loop {
    do_at: usize,
    body_open: usize,
    body_end: usize,
    end: usize,
    counter: Text,
    bound: Text,
}

fn loops(part: &View) -> Vec<Loop> {
    let clean = &part.clean;
    let mut found = vec![];
    let compare_re = re(&format!(r"\s*({IDENT})\s*<\s*([\s\S]+?)\s*\Z"));
    for m in finditer(&re(r"\bdo\s*\{"), clean, part.opening + 1, part.end) {
        let body_open = m[1].unwrap() - 1;
        let body_end = match close(clean, body_open, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let region = slice(clean, body_end, part.end);
        let Some(tail) = re(r"\s*while\s*\(").match_at(region, 0) else { continue };
        let cond_open = body_end + tail[1].unwrap() - 1;
        let cond_end = match close(clean, cond_open, '(', ')') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let semi_re = re(r"\s*;");
        let Some(semi) = semi_re.match_at(slice_from(clean, cond_end), 0) else { continue };
        let inside = slice(clean, cond_open + 1, cond_end - 1);
        let Some(compare) = compare_re.match_at(inside, 0) else { continue };
        found.push(Loop {
            do_at: m[0].unwrap(),
            body_open,
            body_end,
            end: cond_end + semi[1].unwrap(),
            counter: group(inside, &compare, 1).to_vec(),
            bound: group(inside, &compare, 2).to_vec(),
        });
    }
    found
}

/// `_guard`: the `if (E)` that directly opens the loop: (start, end, E).
fn guard(clean: &[char], lp: &Loop, floor: usize) -> Option<(usize, usize, Text)> {
    let mut before = rstrip(slice(clean, floor, lp.do_at));
    let brace = before.last() == Some(&'{');
    if brace {
        before = rstrip(&before[..before.len() - 1]);
    }
    if before.last() != Some(&')') {
        return None;
    }
    let mut depth = 0i64;
    let mut start = None;
    for at in (0..before.len()).rev() {
        depth += match before[at] {
            ')' => 1,
            '(' => -1,
            _ => 0,
        };
        if depth == 0 {
            start = Some(at);
            break;
        }
    }
    let start = start?;
    let head = rstrip(&before[..start]);
    if !head.ends_with(&['i', 'f']) || (head.len() > 2 && re(r"\w").match_at(&head[head.len() - 3..head.len() - 2], 0).is_some()) {
        return None;
    }
    let condition = strip(&before[start + 1..before.len() - 1]).to_vec();
    let guard_start = floor + head.len() - 2;
    let mut end = lp.end;
    if brace {
        let rest = slice_from(clean, lp.end);
        let shut = re(r"\s*\}").match_at(rest, 0)?;
        end = lp.end + shut[1].unwrap();
    }
    Some((guard_start, end, condition))
}

type Zero = (usize, usize);

/// `_rewrite`: the edits that index this loop's cursor by its counter (None: refused; Err: Python raises).
fn rewrite(source: &[char], part: &View, lp: &Loop) -> Result<Option<(Vec<Edit>, Zero)>, ()> {
    let clean = &part.clean;
    let body = slice(clean, lp.body_open + 1, lp.body_end - 1);
    let counter = string(&lp.counter);
    let c = esc(&lp.counter);
    if re(r"\b(?:continue|break|goto|return|switch|case|default)\b").search(body, 0).is_some() {
        return Ok(None);
    }
    let steps: Vec<_> = finditer(&step_q(), body, 0, body.len()).into_iter().filter(|h| balanced(body, h[0].unwrap()) && !super::pointer_walk_to_index::follows_pointer_cast(body, h[0].unwrap())).collect();
    if steps.len() != 1 {
        return Ok(None);
    }
    let step = &steps[0];
    let q = group(body, step, 1).to_vec();
    let literal = group(body, step, 2);
    // `int(text, 0)`
    let size: i128 = if literal.len() > 1 && (literal[1] == 'x' || literal[1] == 'X') {
        py_int(&literal[2..], 16).ok_or(())?
    } else {
        if literal.len() > 1 && literal[0] == '0' && literal.iter().any(|&d| d != '0') {
            return Err(());
        }
        py_int(literal, 10).ok_or(())?
    };
    if size <= 0 || q == lp.counter {
        return Ok(None);
    }
    let q_text = string(&q);
    let qe = esc(&q);
    let incs: Vec<_> = finditer(&increment_re(&c), body, 0, body.len()).into_iter().filter(|h| !super::pointer_walk_to_index::follows_pointer_cast(body, h[0].unwrap())).collect();
    if incs.len() != 1 || !balanced(body, incs[0][0].unwrap()) {
        return Ok(None);
    }
    let writes = re(&format!(
        r"(?<![\w.>]){c}\s*(?:=(?!=)|[-*/|&^%]=|<<=|>>=|\+=(?!\s*1\s*;))|--\s*{c}\b|(?<![\w.>]){c}\s*--|(?&)\s*{c}\b"
    ));
    if writes.search(body, 0).is_some() {
        return Ok(None);
    }
    let q_use = re(&format!(r"(?<![\w.>]){qe}\b"));
    let wrapped_re = re(r"(?:\s*\))*");
    let index_re = re(r"\s*\[");
    let mut reads: Vec<(usize, usize, Text)> = vec![];
    for u in finditer(&q_use, body, 0, body.len()) {
        let (us, ue) = span(&u, 0);
        if us == step[2].unwrap() {
            continue;
        }
        let wrapped_end = wrapped_re.match_at(slice_from(body, ue), 0).unwrap()[1].unwrap();
        let Some(indexed) = index_re.match_at(slice_from(body, ue + wrapped_end), 0) else { return Ok(None) };
        let mut first = us;
        let closers = slice(body, ue, ue + wrapped_end).iter().filter(|&&x| x == ')').count();
        for _ in 0..closers {
            let held = rstrip(&body[..first]);
            if held.last() != Some(&'(') {
                return Ok(None);
            }
            first = held.len() - 1;
        }
        let at = ue + wrapped_end + indexed[1].unwrap() - 1;
        let shut = match close(body, at, '[', ']') {
            Some(s) if s != 0 => s,
            _ => return Ok(None),
        };
        let index = slice(body, at + 1, shut - 1).to_vec();
        if q_use.search(&index, 0).is_some() {
            return Ok(None);
        }
        if us > step[0].unwrap() {
            return Ok(None);
        }
        reads.push((first, shut, index));
    }
    if reads.is_empty() {
        return Ok(None);
    }
    let floor = part.opening + 1;
    let before = slice(clean, floor, lp.do_at);
    let assigned = finditer(&re(&format!(r"(?<![\w.>]){qe}\s*=(?!=)[^;]*;")), before, 0, before.len());
    let zero = finditer(&re(&format!(r"(?<![\w.>]){c}\s*=\s*0\s*;")), before, 0, before.len());
    if assigned.is_empty() || zero.is_empty() {
        return Ok(None);
    }
    let zl = zero.last().unwrap();
    let counter_use = re(&format!(r"(?<![\w.>]){c}\b"));
    if counter_use.search(slice_from(before, zl[1].unwrap()), 0).is_some() && guard(clean, lp, floor).is_none() {
        return Ok(None);
    }
    let after = slice(clean, lp.end, part.end);
    if let Some(later) = q_use.search(after, 0) {
        if re(r"\s*=(?!=)").match_at(slice_from(after, later[1].unwrap()), 0).is_none() {
            return Ok(None);
        }
    }
    let base = lp.body_open + 1;
    let mut edits: Vec<Edit> = vec![];
    for (start, shut, index) in &reads {
        let inner = strip(index);
        let scaled = if size != 1 { format!("{counter} * {size}") } else { counter.clone() };
        let new = if inner == ['0'] { format!("{q_text}[{scaled}]") } else { format!("{q_text}[{scaled} + {}]", string(inner)) };
        edits.push((base + start, base + shut, chars(&new)));
    }
    edits.push((base + step[0].unwrap(), base + step[1].unwrap(), vec![]));
    let _ = source;
    Ok(Some((edits, (zl[0].unwrap(), zl[1].unwrap()))))
}

// ---- m2c's field cursors: `M2C_FIELD(p, T, off)` with `p` stepped beside the counter, written as the base indexed by it.

/// A loop of any spelling, `goto` ones included: what runs each time is `body`, the whole statement is `start..end`.
struct FieldLoop {
    start: usize,
    end: usize,
    body: (usize, usize),
    /// The `for` header's `(init; cond; inc)` parts, or the `goto` loop's (label, condition).
    header: Option<(Text, Text, Text)>,
    goto: Option<Text>,
}

fn field_loops(part: &View) -> Vec<FieldLoop> {
    let clean = &part.clean;
    let mut found: Vec<FieldLoop> = loops(part)
        .into_iter()
        .map(|l| FieldLoop { start: l.do_at, end: l.end, body: (l.body_open + 1, l.body_end - 1), header: None, goto: None })
        .collect();
    let for_re = re(r"(?<![\w.])for\s*\(([^;(){}]*);([^;{}]*);([^;{}]*?)\)\s*\{");
    for m in finditer(&for_re, clean, part.opening + 1, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(shut) = close(clean, open, '{', '}').filter(|&e| e != 0) else { continue };
        let header = Some((group(clean, &m, 1).to_vec(), group(clean, &m, 2).to_vec(), group(clean, &m, 3).to_vec()));
        found.push(FieldLoop { start: m[0].unwrap(), end: shut, body: (open + 1, shut - 1), header, goto: None });
    }
    let label_re = re(r"(?<=[;{}])\s*\b([A-Za-z_]\w*)\s*:(?!:)");
    for m in finditer(&label_re, clean, part.opening, part.end) {
        let label = group(clean, &m, 1).to_vec();
        if label == chars("default") {
            continue;
        }
        let back = re(&format!(r"(?<![\w.])if\s*\(([^;{{}}]*)\)\s*(?:\{{\s*goto\s+{0}\s*;\s*\}}|goto\s+{0}\s*;)", esc(&label)));
        let found_back = finditer(&back, clean, m[1].unwrap(), part.end);
        let [b] = found_back.as_slice() else { continue };
        let at = m[2].unwrap();
        // a body in braces of its own, or a `do { } while (0)`, is the body inside them
        let mut body = (m[1].unwrap(), b[0].unwrap());
        let once = re(r"\s*while\s*\(\s*0\s*\)\s*;");
        loop {
            let lead = slice(clean, body.0, body.1).iter().take_while(|&&c| py_isspace(c)).count();
            let mut open = body.0 + lead;
            let looped = slice(clean, open, body.1).starts_with(&['d', 'o']);
            if looped {
                open += 2 + slice(clean, open + 2, body.1).iter().take_while(|&&c| py_isspace(c)).count();
            }
            if clean.get(open) != Some(&'{') {
                break;
            }
            let Some(mut shut) = close(clean, open, '{', '}').filter(|&x| x != 0 && x <= body.1) else { break };
            let inside = shut - 1;
            if looped {
                let Some(tail) = once.match_at(slice_from(clean, shut), 0) else { break };
                shut += tail[1].unwrap();
            }
            if shut > body.1 || !slice(clean, shut, body.1).iter().all(|&c| py_isspace(c)) {
                break;
            }
            body = (open + 1, inside);
        }
        found.push(FieldLoop {
            start: at,
            end: b[1].unwrap(),
            body,
            header: None,
            goto: Some(group(clean, b, 1).to_vec()),
        });
    }
    found
}

/// Bytes `p += 1` moves a cursor of this declared type. m2c types a cursor it steps in bytes `void **` at times.
fn step_bytes(kind: &[char]) -> Option<i128> {
    let kind: String = kind.iter().filter(|&&c| !py_isspace(c)).collect::<String>().replace("volatile", "").replace("const", "");
    let base = kind.trim_end_matches('*');
    match kind.len() - base.len() {
        0 => matches!(base, "s32" | "u32" | "int").then_some(1),
        1 => match base {
            "void" | "s8" | "u8" | "char" => Some(1),
            "s16" | "u16" | "short" => Some(2),
            "s32" | "u32" | "f32" | "int" | "float" | "M2C_UNK" => Some(4),
            "f64" => Some(8),
            _ => None,
        },
        _ => Some(if base == "void" { 1 } else { 4 }),
    }
}

struct FieldUse {
    /// The text replaced: the cursor inside `M2C_FIELD(`, or `(s8 *)p + K` up to the paren that shuts it.
    at: (usize, usize),
    offset: (usize, usize),
    byte_cast: bool,
    /// `(T *) p`, `(u8 *) p`: the cursor alone is written as the moved base.
    whole: bool,
}

struct FieldCursor {
    base: Text,
    scale: i128,
    uses: Vec<FieldUse>,
    cuts: Vec<(usize, usize)>,
    /// Read after the counter's step: right only where the step moves into a `for` header.
    late: bool,
}

fn line_cut(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let a = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let b = source[end..].iter().position(|&c| c == '\n').map_or(source.len(), |p| end + p + 1);
    if source[a..start].iter().chain(&source[end..b]).all(|&c| py_isspace(c)) { (a, b) } else { (start, end) }
}

/// The third argument of the `M2C_FIELD(` whose first argument ends at `at`: (start, end).
fn third_argument(clean: &[char], at: usize, limit: usize) -> Option<(usize, usize)> {
    let (mut depth, mut commas, mut start) = (0i64, 0, 0);
    for i in at..limit {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' if depth == 0 => return (commas == 2).then_some((start, i)),
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                commas += 1;
                start = i + 1;
            }
            _ => {}
        }
    }
    None
}

fn field_cursor(source: &[char], part: &View, lp: &FieldLoop, p: &[char], counter_at: usize) -> Option<FieldCursor> {
    let clean = &part.clean;
    let pe = esc(p);
    let (lo, hi) = lp.body;
    let declared = re(&format!(r"[{{;}}]\s*(void|[su](?:8|16|32)|f32|f64|char|short|int|M2C_UNK)\b\s*(\**)\s*{pe}\s*;"));
    // `p += K`, or `p = (u8 *) p + K`, which steps bytes whatever `p` is
    let step_re = re(&format!(
        r"(?<![\w.>]){pe}\s*(?:\+=|=\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*{pe}\s*\+)\s*(0[xX][0-9a-fA-F]+|[1-9]\d*)\s*;"
    ));
    let mut in_bytes = false;
    let mut size = None;
    let mut steps = vec![];
    for m in finditer(&step_re, clean, lo, hi) {
        let before = rstrip(&clean[..m[0].unwrap()]);
        if !matches!(before.last(), Some(';' | '{' | '}' | ':')) {
            return None;
        }
        let k = group(clean, &m, 1);
        let k = if k.len() > 1 && (k[1] == 'x' || k[1] == 'X') { py_int(&k[2..], 16)? } else { py_int(k, 10)? };
        if size.replace(k).is_some_and(|old| old != k) {
            return None;
        }
        in_bytes |= clean[m[0].unwrap()..m[1].unwrap()].contains(&'(');
        steps.push((m[0].unwrap(), m[1].unwrap()));
    }
    let size = size?;
    let body = slice(clean, part.opening, part.end);
    let scale_of = if in_bytes { 1 } else {
        let kind = declared.search(body, 0)?;
        step_bytes(&[group(body, &kind, 1), group(body, &kind, 2)].concat())?
    };
    let field = re(r"(?<![\w.>])M2C_FIELD\s*\(\s*\Z");
    let cast = re(r"\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\Z");
    let plus = re(r"\s*\+\s*");
    let other_path = re(r"\b(?:break|case|default|else)\b");
    let mut uses = vec![];
    let mut late = false;
    for m in finditer(&re(&format!(r"(?<![\w.>]){pe}\b")), clean, lo, hi) {
        let (s, e) = span(&m, 0);
        if steps.iter().any(|&(a, b)| a <= s && s < b) {
            continue;
        }
        // the counter and the cursor must have been stepped the same number of times here
        late |= s > counter_at;
        if steps.iter().any(|&(_, b)| b <= s && other_path.search(slice(clean, b, s), 0).is_none()) {
            return None;
        }
        if field.search(slice(clean, lo, s), 0).is_some() {
            uses.push(FieldUse { at: (s, e), offset: third_argument(clean, e, hi)?, byte_cast: false, whole: false });
            continue;
        }
        let pointer = re(r"\(\s*[A-Za-z_]\w*\s*\*\s*\)\s*\Z");
        if pointer.search(slice(clean, lo, s), 0).is_some() && plus.match_at(slice_from(clean, e), 0).is_none() {
            uses.push(FieldUse { at: (s, e), offset: (e, e), byte_cast: false, whole: true });
            continue;
        }
        let head = cast.search(slice(clean, lo, s), 0)?;
        let cast_at = lo + head[0].unwrap();
        let shut_of = rstrip(&clean[..cast_at]);
        if shut_of.last() != Some(&'(') {
            return None;
        }
        let shut = close(clean, shut_of.len() - 1, '(', ')').filter(|&x| x != 0)? - 1;
        let add = plus.match_at(slice_from(clean, e), 0)?;
        uses.push(FieldUse { at: (cast_at, shut), offset: (e + add[1].unwrap(), shut), byte_cast: true, whole: false });
    }
    if uses.is_empty() {
        return None;
    }
    // set once before the loop, not read in between, and not read after it
    let set = finditer(&re(&format!(r"(?<![\w.>]){pe}\s*=(?!=)\s*([^;=]+?)\s*;")), clean, part.opening, lp.start);
    let set = set.last()?;
    let used = re(&format!(r"(?<![\w.>]){pe}\b"));
    if used.search(slice(clean, set[1].unwrap(), lp.start), 0).is_some() {
        return None;
    }
    let after = slice(clean, lp.end, part.end);
    if let Some(later) = used.search(after, 0) {
        if re(r"\s*=(?!=)").match_at(slice_from(after, later[1].unwrap()), 0).is_none() {
            return None;
        }
    }
    let from = group(clean, set, 1).to_vec();
    let mut cuts: Vec<(usize, usize)> = steps.iter().map(|&(a, b)| line_cut(source, a, b)).collect();
    // a copy of a name nothing writes (a parameter) is that name; anything else stays in the local
    let plain = re(&format!(r"\A{IDENT}\Z")).match_at(&from, 0).is_some();
    let written = |n: &[char]| {
        let n = esc(n);
        re(&format!(r"(?<![\w.>]){n}\s*(?:=(?!=)|[-+*/|&^]=|\+\+|--)|(?:\+\+|--)\s*{n}\b")).search(slice(clean, part.opening, part.end), 0).is_some()
    };
    let base = if plain && from != chars("NULL") && !written(&from) {
        cuts.push(line_cut(source, set[0].unwrap(), set[1].unwrap()));
        from
    } else {
        p.to_vec()
    };
    Some(FieldCursor { base, scale: size * scale_of, uses, cuts, late })
}

/// The edits for one loop's cursors, the offsets indexed (`K + i * S`) or the base moved (`(char *)p + i * S`).
fn field_edits(source: &[char], cursors: &[FieldCursor], counter: &[char], moved_base: bool) -> Vec<Edit> {
    let i = string(counter);
    let mut edits: Vec<Edit> = vec![];
    for c in cursors {
        let term = if c.scale == 1 { i.clone() } else if c.scale > 9 { format!("{i} * 0x{:X}", c.scale) } else { format!("{i} * {}", c.scale) };
        let base = string(&c.base);
        for u in &c.uses {
            let k = string(strip(&source[u.offset.0..u.offset.1]));
            let sum = if k == "0" { term.clone() } else { format!("{k} + {term}") };
            if u.whole {
                edits.push((u.at.0, u.at.1, chars(&format!("((u8 *){base} + {term})"))));
                continue;
            }
            let new = match (u.byte_cast, moved_base) {
                (true, false) => format!("(s8 *){base} + ({sum})"),
                (true, true) => format!("(s8 *)((char *){base} + {term}) + {k}"),
                (false, false) => base.clone(),
                (false, true) => format!("(char *){base} + {term}"),
            };
            edits.push((u.at.0, u.at.1, chars(&new)));
            if !u.byte_cast && !moved_base {
                edits.push((u.offset.0, u.offset.1, chars(&format!(" {sum}"))));
            }
        }
        edits.extend(c.cuts.iter().map(|&(a, b)| (a, b, vec![])));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    edits
}

/// `if (n > 0) { sets; label: body; if (i < n) goto label; }` as `for (i = 0; i < n; i++) { body }`.
fn guarded_for(source: &[char], part: &View, lp: &FieldLoop, cursors: &[FieldCursor], counter: &[char], inc: (usize, usize)) -> Option<Text> {
    let clean = &part.clean;
    let condition = lp.goto.as_ref()?;
    let c = esc(counter);
    let less = re(&format!(r"\A\s*(?:\([^()]*\)\s*)?{c}\s*<\s*(?:\([^()]*\)\s*)?([\w>.\-]+)\s*\Z")).match_at(condition, 0)?;
    let bound = group(condition, &less, 1).to_vec();
    let guard_re = re(&format!(
        r"(?<![\w.])if\s*\(\s*(?:\([^()]*\)\s*)?{}\s*(?:>\s*0|!=\s*0)\s*\)\s*\{{",
        esc(&bound)
    ));
    let guards = finditer(&guard_re, clean, part.opening, lp.start);
    if bound.first().is_some_and(|c| c.is_ascii_digit()) && bound != ['0'] {
        // a constant bound needs no guard: the label and the jump back are the loop
        let mut inner = field_edits(source, cursors, counter, false);
        let (a, b) = line_cut(source, inc.0, inc.1);
        inner.push((a, b, vec![]));
        let (lo, hi) = lp.body;
        let outside: Vec<Edit> = inner.iter().filter(|e| e.1 <= lp.start).cloned().collect();
        inner.retain(|e| e.0 >= lo && e.1 <= hi);
        inner.sort_by_key(|e| (e.0, e.1));
        let inner: Vec<Edit> = inner.into_iter().map(|(s, e, r)| (s - lo, e - lo, r)).collect();
        let i = string(counter);
        let text = format!(
            "for ({i} = 0; {}; {i}++) {{\n        {}\n    }}",
            string(strip(condition)),
            string(strip(&edit(&source[lo..hi], &inner)))
        );
        let mut all = outside;
        all.push((lp.start, lp.end, chars(&text)));
        all.sort_by_key(|e| (e.0, e.1));
        return Some(edit(source, &all));
    }
    let g = guards.last()?;
    let open = g[1].unwrap() - 1;
    let end = close(clean, open, '{', '}').filter(|&e| e != 0)?;
    if end < lp.end || slice(clean, lp.end, end - 1).iter().any(|&ch| !py_isspace(ch)) {
        return None;
    }
    // before the label: nothing but the cursors' and the counter's settings
    let cuts: Vec<(usize, usize)> = cursors.iter().flat_map(|x| x.cuts.iter().copied()).collect();
    let mut left: Vec<Edit> = cuts.iter().filter(|&&(a, b)| a >= open && b <= lp.start).map(|&(a, b)| (a - open, b - open, vec![])).collect();
    left.sort_by_key(|e| (e.0, e.1));
    let mut before = edit(&clean[open..lp.start], &left)[1..].to_vec();
    let zero = re(&format!(r"(?<![\w.>]){c}\s*=\s*0\s*;"));
    if let Some(z) = zero.search(&before, 0) {
        before.drain(z[0].unwrap()..z[1].unwrap());
    }
    let setting = re(&format!(r"\A(?:\s*{IDENT}\s*=(?!=)\s*&?\s*{IDENT}\s*;)*\s*\Z"));
    if setting.match_at(&before, 0).is_none() {
        return None;
    }
    let settings = string(strip(&before));
    let (lo, hi) = lp.body;
    let mut inner: Vec<Edit> = field_edits(source, cursors, counter, false);
    let (a, b) = line_cut(source, inc.0, inc.1);
    inner.push((a, b, vec![]));
    inner.retain(|e| e.0 >= lo && e.1 <= hi);
    inner.sort_by_key(|e| (e.0, e.1));
    let inner: Vec<Edit> = inner.into_iter().map(|(s, e, r)| (s - lo, e - lo, r)).collect();
    let body = string(strip(&edit(&source[lo..hi], &inner)));
    let i = string(counter);
    let loop_text = format!("for ({i} = 0; {}; {i}++) {{\n        {body}\n    }}", string(strip(condition)));
    let text = if settings.is_empty() { loop_text } else { format!("{settings}\n    {loop_text}") };
    Some(edit(source, &[(g[0].unwrap(), end, chars(&text))]))
}

fn field_cursor_variants(source: &[char], part: &View) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let mut out = vec![];
    if re(r"\bM2C_FIELD\b|\(\s*(?:s8|u8)\s*\*\s*\)").search(slice(clean, part.opening, part.end), 0).is_none() {
        return out;
    }
    for lp in field_loops(part) {
        let (lo, hi) = lp.body;
        let inner = slice(clean, lo, hi);
        if re(r"\bcontinue\b").search(inner, 0).is_some() {
            continue;
        }
        let bumped = re(&format!(r"(?<![\w.>])(?:({IDENT})\s*(?:\+\+|\+=\s*1\b)|\+\+\s*({IDENT}))"));
        let name_of = |t: &[char], m: &[Option<usize>]| if m[2].is_some() { group(t, m, 1).to_vec() } else { group(t, m, 2).to_vec() };
        let (counter, inc) = match &lp.header {
            Some((_, _, step)) => {
                let Some(m) = bumped.match_at(strip(step), 0) else { continue };
                (name_of(strip(step), &m), None)
            }
            None => {
                let all: Vec<(Text, usize, usize)> = finditer(&bumped, clean, lo, hi)
                    .into_iter()
                    .filter(|m| {
                        matches!(rstrip(&clean[..m[0].unwrap()]).last(), Some(';' | '{' | '}'))
                            && re(r"\s*;").match_at(slice_from(clean, m[1].unwrap()), 0).is_some()
                            && balanced(inner, m[0].unwrap() - lo)
                    })
                    .map(|m| (name_of(clean, &m), m[0].unwrap(), m[1].unwrap()))
                    .collect();
                let [one] = all.as_slice() else { continue };
                let semi = one.2 + clean[one.2..].iter().position(|&c| c == ';').unwrap() + 1;
                (one.0.clone(), Some((one.1, semi)))
            }
        };
        let c = esc(&counter);
        let writes = re(&format!(r"(?<![\w.>]){c}\s*=(?!=)|(?<![\w.>&])&\s*{c}\b"));
        if writes.search(inner, 0).is_some() || finditer(&increment_re(&c), clean, lo, hi).len() != inc.is_some() as usize {
            continue;
        }
        // the counter starts at 0: the `for`'s own start, or the last value given before the loop
        let init = lp.header.as_ref().map(|h| string(strip(&h.0))).unwrap_or_default();
        let zero = if init.is_empty() {
            let set = finditer(&re(&format!(r"(?<![\w.>]){c}\s*=(?!=)\s*([^;=]+?)\s*;")), clean, 0, lp.start);
            set.last().is_some_and(|m| group(clean, m, 1) == ['0'])
        } else {
            re(&format!(r"\A{c}\s*=\s*0\Z")).match_at(&chars(&init), 0).is_some()
        };
        if !zero {
            continue;
        }
        let recast = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\1\s*\+"));
        let mut names: Vec<Text> = finditer(&step_q(), clean, lo, hi).iter().chain(finditer(&recast, clean, lo, hi).iter()).map(|m| group(clean, m, 1).to_vec()).filter(|n| *n != counter).collect();
        names.sort();
        names.dedup();
        let at = inc.map_or(hi, |x| x.0);
        let mut cursors: Vec<FieldCursor> = names.iter().filter_map(|p| field_cursor(source, part, &lp, p, at)).collect();
        if cursors.is_empty() {
            continue;
        }
        // a counter nothing else in the body reads can move into a `for` header from anywhere
        let alone = re(&format!(r"(?<![\w.>]){c}\b")).find_all(inner).len() == 1;
        if !(alone && inc.is_some()) {
            cursors.retain(|x| !x.late);
        }
        if cursors.is_empty() {
            continue;
        }
        if let Some(inc) = inc {
            if let Some(text) = guarded_for(source, part, &lp, &cursors, &counter, inc) {
                out.push((FOR_FAMILY.to_string(), text));
            }
        }
        // a read after the counter's step: the step goes to the end of the body
        let mut last: Vec<Edit> = vec![];
        if let Some(inc) = inc.filter(|_| cursors.iter().any(|x| x.late)) {
            let (a, b) = line_cut(source, inc.0, inc.1);
            let end = source[..hi].iter().rposition(|&c| c == '\n').map_or(hi, |p| p + 1).max(b);
            last.push((a, b, vec![]));
            last.push((end, end, chars(&format!("        {} += 1;\n", string(&counter)))));
        }
        for moved in [false, true] {
            let mut edits = field_edits(source, &cursors, &counter, moved);
            edits.extend(last.iter().cloned());
            edits.sort_by_key(|e| (e.0, e.1));
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
        if !last.is_empty() {
            continue;
        }
        if let Some(condition) = &lp.goto {
            let mut edits = field_edits(source, &cursors, &counter, false);
            edits.push((lp.start, lp.body.0, chars("do {")));
            edits.push((lp.body.1, lp.end, chars(&format!("}} while ({});", string(strip(condition))))));
            // a body that had braces of its own keeps one pair
            if slice(clean, lp.start, lp.body.0).contains(&'{') {
                edits.retain(|e| e.0 != lp.start && e.0 != lp.body.1);
                let brace = lp.start + slice(clean, lp.start, lp.body.0).iter().position(|&c| c == '{').unwrap();
                let shut = lp.body.1 + slice(clean, lp.body.1, lp.end).iter().position(|&c| c == '}').unwrap();
                edits.push((lp.start, brace, chars("do ")));
                edits.push((shut + 1, lp.end, chars(&format!(" while ({});", string(strip(condition))))));
            }
            edits.sort_by_key(|e| (e.0, e.1));
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut plain: Vec<Vec<Edit>> = vec![];
    let mut forms: Vec<Vec<Edit>> = vec![];
    let zero_test = re(r"([\s\S]+?)\s*(?:>\s*0|!=\s*0)\Z");
    for lp in loops(&part) {
        if lp.counter == strip(&lp.bound) {
            continue;
        }
        let Some((edits, zero)) = rewrite(source, &part, &lp)? else { continue };
        plain.push(edits.clone());
        let g = guard(&part.clean, &lp, part.opening + 1);
        let body = slice(&part.clean, lp.body_open + 1, lp.body_end - 1);
        let steps: Vec<_> = finditer(&increment_re(&esc(&lp.counter)), body, 0, body.len()).into_iter().filter(|h| !super::pointer_walk_to_index::follows_pointer_cast(body, h[0].unwrap())).collect();
        let Some(g) = g else { continue };
        if steps.is_empty() {
            continue;
        }
        let rest = slice_from(body, steps[0][1].unwrap());
        // `re.search(r'\S', _STEP_Q.sub('', rest))`
        let mut leftover = false;
        let mut at = 0;
        for h in finditer(&step_q(), rest, 0, rest.len()).into_iter().filter(|h| !super::pointer_walk_to_index::follows_pointer_cast(rest, h[0].unwrap())) {
            leftover |= rest[at..h[0].unwrap()].iter().any(|&ch| !py_isspace(ch));
            at = h[1].unwrap();
        }
        leftover |= rest[at..].iter().any(|&ch| !py_isspace(ch));
        if leftover {
            continue;
        }
        let condition = &g.2;
        let bound = strip(&lp.bound).to_vec();
        let zt = zero_test.match_at(condition, 0);
        let e: &[char] = match &zt {
            Some(z) => group(condition, z, 1),
            None => condition,
        };
        let squash = |t: &[char]| -> Text { t.iter().filter(|&&ch| !py_isspace(ch)).cloned().collect() };
        let equal = squash(e) == squash(&bound);
        // `_IMPURE.search(re.sub(r'\[[^\]]*\]', '', bound))`
        let mut stripped: Text = vec![];
        let mut at = 0;
        for h in finditer(&re(r"\[[^\]]*\]"), &bound, 0, bound.len()) {
            stripped.extend_from_slice(&bound[at..h[0].unwrap()]);
            at = h[1].unwrap();
        }
        stripped.extend_from_slice(&bound[at..]);
        if !equal || re(r"\+\+|--|[^=!<>]=[^=]|\(|\bsizeof\b").search(&stripped, 0).is_some() {
            continue;
        }
        let base = lp.body_open + 1;
        let zero_start = part.opening + 1 + zero.0;
        let zero_end = part.opening + 1 + zero.1;
        let mut keep: Vec<Edit> = edits.clone();
        keep.push((base + steps[0][0].unwrap(), base + steps[0][1].unwrap(), vec![]));
        let rel: Vec<Edit> = keep.into_iter().map(|(s, e, r)| (s - base, e - base, r)).collect();
        let inside = edit(slice(source, base, lp.body_end - 1), &rel);
        let counter = string(&lp.counter);
        let text = format!("for ({counter} = 0; {counter} < {}; {counter}++) {{{}}}", string(&bound), string(&inside));
        forms.push(vec![(zero_start, zero_end, vec![]), (g.0, g.1, chars(&text))]);
    }
    let mut out: Vec<(String, Text)> = field_cursor_variants(source, &part);
    if !plain.is_empty() {
        let all: Vec<Edit> = plain.iter().flatten().cloned().collect();
        out.push((FAMILY.to_string(), edit(source, &all)));
    }
    if !forms.is_empty() {
        let all: Vec<Edit> = forms.iter().flatten().cloned().collect();
        out.push((FOR_FAMILY.to_string(), edit(source, &all)));
    }
    if plain.len() > 1 {
        for g in plain.iter().take(2) {
            out.push((FAMILY.to_string(), edit(source, g)));
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for o in out {
        if !unique.contains(&o) {
            unique.push(o);
        }
    }
    unique.truncate(MAX_CHILDREN);
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_base_index_loop.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&chars(src), &chars("f")).unwrap().into_iter().map(|(_, t)| string(&t)).collect()
    }

    #[test]
    fn field_cursors_are_indexed_off_what_they_started_at() {
        let src = "void f(void *a) {\n    void **v;\n    void *w;\n    s32 i;\n    i = 0;\n    v = a;\n    w = *a;\n    do {\n        M2C_FIELD(w, f32 *, 0x10) = M2C_FIELD(v, f32 *, 4);\n        v += 4;\n        i += 1;\n        w += 4;\n    } while (i < 3);\n}\n";
        let got = all(src);
        assert!(got[0].contains("M2C_FIELD(w, f32 *, 0x10 + i * 4) = M2C_FIELD(a, f32 *, 4 + i * 4);"), "{}", got[0]);
        assert!(!got[0].contains("+= 4") && !got[0].contains("v = a;"), "{}", got[0]);
        assert!(got[1].contains("M2C_FIELD((char *)a + i * 4, f32 *, 4)"), "{}", got[1]);
    }

    #[test]
    fn a_step_in_every_arm_and_a_guarded_goto_loop() {
        let arms = "void f(void *a) {\n    void *p;\n    s32 i;\n    p = a;\n    i = 0;\n    for (; i < 4; i++) {\n        switch (i) {\n        case 0:\n            M2C_FIELD(p, s32 *, 0) = 1;\n            p += 4;\n            break;\n        default:\n            M2C_FIELD(p, s32 *, 0) = 2;\n            p += 4;\n            break;\n        }\n    }\n}\n";
        assert!(all(arms)[0].contains("M2C_FIELD(a, s32 *, i * 4) = 2;"), "{:?}", all(arms));
        let goto = "void f(void *a, s32 n) {\n    void *p;\n    s32 i = 0;\n    if (n > 0) {\n        p = a;\n        top:\n        {\n            (*(s16 *)((s8 *)p + 2)) = 1;\n            p += 0x14;\n            i += 1;\n        }\n        if ((s32) i < n)\n        {\n            goto top;\n        }\n    }\n}\n";
        let got = all(goto);
        assert!(got[0].contains("for (i = 0; (s32) i < n; i++) {"), "{}", got[0]);
        assert!(got[0].contains("(s8 *)a + (2 + i * 0x14)") && !got[0].contains("goto"), "{}", got[0]);
        assert!(got[3].contains("do {") && got[3].contains("} while ((s32) i < n);") && !got[3].contains("goto"), "{}", got[3]);
    }

    #[test]
    fn byte_stepped_cursors_read_through_casts() {
        let src = "void f(void *a) {\n    void *p;\n    s32 i;\n    i = 0;\n    p = a;\n    top: { do {\n        i += 1;\n        g(((Rec *) p)->m8);\n        p = (u8 *)p + 0xC;\n    } while (0); } if (i < 4) goto top;\n}\n";
        let src = src.replace("        i += 1;\n        g(((Rec *) p)->m8);\n", "        g(((Rec *) p)->m8);\n        i += 1;\n");
        let got = all(&src);
        assert!(got[0].contains("for (i = 0; i < 4; i++) {") && got[0].contains("((Rec *) ((u8 *)a + i * 0xC))->m8"), "{}", got[0]);
        assert!(!got[0].contains("goto"), "{}", got[0]);
    }

    #[test]
    fn a_read_after_the_step_is_left_alone() {
        let src = "void f(void *a) {\n    void *p;\n    s32 i;\n    i = 0;\n    p = a;\n    do {\n        p += 4;\n        M2C_FIELD(p, s32 *, 0) = 1;\n        i += 1;\n    } while (i < 3);\n}\n";
        assert!(all(src).is_empty(), "{:?}", all(src));
    }
}
