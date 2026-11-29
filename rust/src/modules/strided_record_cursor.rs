//! strided_record_cursor.py: byte cursors stepped by one stride, written as one pointer to a record of that size
//! (plus the counted `goto` loop as `do`/`while`).
//! Public (Python names): [`variants`]`(source, name) -> Result<Vec<(family, text)>, Bail>`, [`counted_goto_loop`], [`FAMILY`], [`LOOP`].
//! `Err(Bail)` (answered `ni`): where the Python raises (`int(..., 0)` on a number with a leading zero, a function whose braces do not
//! close, a function name that is not called) or a number beyond `i128`.
use super::cs;
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, negate, re};
use super::wave21a_util::{encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

pub const FAMILY: &str = "strided_record_cursor";
pub const LOOP: &str = "strided_record_loop";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?";
const BYTE: &str = r"(?:char|signed\s+char|unsigned\s+char|[su]8)";
const MAX_STRIDE: i128 = 0x400;
const MIN_FIELDS: usize = 3;

type Edits = Vec<(usize, usize, Text)>;

/// `_number(text)`: `int(re.sub(r'[\suU]', '', text), 0)`.
fn number(text: &[char]) -> Result<i128, Bail> {
    let t: Text = text.iter().copied().filter(|&c| !py_isspace(c) && c != 'u' && c != 'U').collect();
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, &t[..]),
    };
    let hex = rest.len() >= 2 && rest[0] == '0' && (rest[1] == 'x' || rest[1] == 'X');
    let (digits, base) = if hex { (&rest[2..], 16u32) } else { (rest, 10u32) };
    if digits.is_empty() || (!hex && digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0')) {
        return Err(Bail);
    }
    let mut v: i128 = 0;
    for &c in digits {
        let d = c.to_digit(base).ok_or(Bail)?;
        v = v.checked_mul(base as i128).and_then(|x| x.checked_add(d as i128)).ok_or(Bail)?;
    }
    Ok(if neg { -v } else { v })
}

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "char" | "signed char" | "unsigned char" | "s8" | "u8" => 1,
        "short" | "unsigned short" | "s16" | "u16" => 2,
        "int" | "unsigned int" | "s32" | "u32" | "f32" | "float" => 4,
        _ => return None,
    })
}

/// `_type(pointer)`: the pointee of a cast `T *` and its size.
fn type_of(pointer: &[char]) -> Option<(String, i128)> {
    let text = super::wave21a_util::collapse(pointer);
    if text.last() != Some(&'*') {
        return None;
    }
    let mut t = text[..text.len() - 1].to_vec();
    while t.last().map_or(false, |&c| py_isspace(c)) {
        t.pop();
    }
    if t.last() == Some(&'*') {
        return Some(("void *".into(), 4));
    }
    let s = st(&t);
    size_of(&s).map(|n| (s, n))
}

struct Access {
    start: usize,
    end: usize,
    typ: String,
    size: i128,
    offset: i128,
}

/// `_accesses(body, name)`.
fn accesses(body: &[char], name: &[char]) -> Result<Vec<Access>, Bail> {
    let n = esc(name);
    let mut found = vec![];
    for hit in re(&format!(r"\bM2C_FIELD\(\s*{n}\s*,\s*([\w ]+?[\s*]*\*)\s*,\s*({NUMBER})\s*\)")).find_all(body) {
        if let Some((typ, size)) = type_of(group(body, &hit, 1)) {
            found.push(Access { start: hit[0].unwrap(), end: hit[1].unwrap(), typ, size, offset: number(group(body, &hit, 2))? });
        }
    }
    let cast = r"\*\s*\(\s*([\w ]+?[\s*]*\*)\s*\)\s*";
    let offset = format!(r"(?:\s*([+-])\s*({NUMBER}))?");
    for pattern in [format!(r"{cast}{n}\b(?!\s*(?:\[|->|\.|\())"), format!(r"{cast}\(\s*{n}{offset}\s*\)")] {
        for hit in re(&pattern).find_all(body) {
            let Some((typ, size)) = type_of(group(body, &hit, 1)) else { continue };
            let mut at = 0;
            if hit.len() > 6 && hit[6].is_some() {
                let v = number(group(body, &hit, 3))?;
                at = if group(body, &hit, 2) == ['-'] { -v } else { v };
            }
            found.push(Access { start: hit[0].unwrap(), end: hit[1].unwrap(), typ, size, offset: at });
        }
    }
    Ok(found)
}

/// `_steps(body, name)`: `(start, end, step)` of `name += S;` and `name = name + S;`.
fn steps(body: &[char], name: &[char]) -> Result<Vec<(usize, usize, i128)>, Bail> {
    let n = esc(name);
    let mut out = vec![];
    for hit in re(&format!(r"(?<![\w.>]){n}\s*(?:\+=\s*({NUMBER})|=\s*{n}\s*\+\s*({NUMBER}))\s*;")).find_all(body) {
        let g = if hit[2].is_some() { 1 } else { 2 };
        out.push((hit[0].unwrap(), hit[1].unwrap(), number(group(body, &hit, g))?));
    }
    Ok(out)
}

/// `_line(body, start, end)`.
fn line(body: &[char], start: usize, end: usize) -> (usize, usize) {
    let first = body[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let last = body[end..].iter().position(|&c| c == '\n').map(|p| end + p);
    let blank = |t: &[char]| t.iter().all(|&c| py_isspace(c));
    match last {
        Some(l) if blank(&body[first..start]) && blank(&body[end..l]) => (first, l + 1),
        _ => (start, end),
    }
}

struct Cursor {
    name: Text,
    decl: (usize, usize),
    init: (usize, usize, (usize, usize)),
    step: (usize, usize, i128),
}

/// `_cursors(body)`: each stepped byte cursor with its declaration, one initialiser and one step.
fn cursors(body: &[char]) -> Result<Vec<Cursor>, Bail> {
    let mut found: Vec<Cursor> = vec![];
    for hit in re(&format!(r"(?:^|(?<=[;{{}}]))\s*({BYTE})\s*\*\s*({IDENT})\s*;")).find_all(body) {
        let name = group(body, &hit, 2).to_vec();
        let st_ = steps(body, &name)?;
        if st_.len() != 1 || !(1 < st_[0].2 && st_[0].2 <= MAX_STRIDE) {
            continue;
        }
        let n = esc(&name);
        let inits: Vec<_> = re(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*([^;]+);"))
            .find_all(body)
            .into_iter()
            .filter(|m| (m[0].unwrap(), m[1].unwrap()) != (st_[0].0, st_[0].1))
            .collect();
        if inits.len() == 1 {
            let m = &inits[0];
            let c = Cursor {
                name: name.clone(),
                decl: (hit[2].unwrap(), hit[1].unwrap()),
                init: (m[0].unwrap(), m[1].unwrap(), (m[2].unwrap(), m[3].unwrap())),
                step: st_[0],
            };
            match found.iter_mut().find(|f| f.name == name) {
                Some(f) => *f = c,
                None => found.push(c),
            }
        }
    }
    Ok(found)
}

struct Built {
    part: View,
    record: String,
    typedef: String,
    edits: Edits,
}

fn cursor<'a>(cs_: &'a [Cursor], n: &[char]) -> Option<&'a Cursor> {
    cs_.iter().find(|c| c.name == n)
}

fn record(source: &[char], name: &[char]) -> Result<Option<Built>, Bail> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&body, 0).is_some() {
        return Ok(None);
    }
    let cursors = cursors(&body)?;
    let mut derived: Vec<(Text, (Text, i128))> = vec![];
    let pat = format!(r"\s*({IDENT})\s*\+\s*({NUMBER})\s*");
    for far in &cursors {
        let init = &body[far.init.2 .0..far.init.2 .1];
        if let Some(hit) = fullmatch(&pat, init) {
            let root = group(init, &hit, 1).to_vec();
            if let Some(rc) = cursor(&cursors, &root) {
                if far.step.2 == rc.step.2 {
                    derived.push((far.name.clone(), (root, number(group(init, &hit, 2))?)));
                }
            }
        }
    }
    for base in cursors.iter().filter(|c| !derived.iter().any(|d| d.0 == c.name)) {
        let children: Vec<(Text, i128)> = derived.iter().filter(|d| d.1 .0 == base.name).map(|d| (d.0.clone(), d.1 .1)).collect();
        if let Some(built) = build(&part, &base.name, &cursors, &children)? {
            return Ok(Some(built));
        }
    }
    Ok(None)
}

fn build(part: &View, base: &[char], cursors: &[Cursor], children: &[(Text, i128)]) -> Result<Option<Built>, Bail> {
    let body = part.body();
    let base_c = cursor(cursors, base).unwrap();
    let stride = base_c.step.2;
    let mut group_: Vec<(Text, i128)> = vec![(base.to_vec(), 0)];
    for c in children {
        match group_.iter_mut().find(|g| g.0 == c.0) {
            Some(g) => g.1 = c.1,
            None => group_.push(c.clone()),
        }
    }
    let b = esc(base);
    let mut peers: BTreeSet<Text> = BTreeSet::new();
    let peer_re = re(&format!(r"\b{b}\s*[!=]=\s*({IDENT})\b(?!\s*[(\[.]|\s*->)|\b({IDENT})\s*[!=]=\s*{b}\b"));
    for hit in peer_re.find_all(body) {
        let other = if hit[2].is_some() { group(body, &hit, 1) } else { group(body, &hit, 2) }.to_vec();
        if other != cs("NULL") && !group_.iter().any(|g| g.0 == other) && steps(body, &other)?.is_empty() {
            peers.insert(other);
        }
    }
    struct Use {
        start: usize,
        end: usize,
        pointer: Text,
        typ: String,
        size: i128,
        offset: i128,
    }
    let mut uses: Vec<Use> = vec![];
    let mut pointers: Vec<(Text, i128)> = group_.clone();
    pointers.extend(peers.iter().map(|p| (p.clone(), 0)));
    for (pointer, at) in &pointers {
        for a in accesses(body, pointer)? {
            uses.push(Use { start: a.start, end: a.end, pointer: pointer.clone(), typ: a.typ, size: a.size, offset: at + a.offset });
        }
    }
    let mut ordered: Vec<&Use> = uses.iter().collect();
    ordered.sort_by_key(|u| peers.contains(&u.pointer));
    let mut fields: Vec<(i128, (String, i128))> = vec![];
    for u in ordered {
        if !(0 <= u.offset && u.offset <= stride - u.size) || u.offset % u.size != 0 {
            return Ok(None);
        }
        match fields.iter().find(|f| f.0 == u.offset) {
            Some(f) => {
                if f.1 .1 != u.size {
                    return Ok(None);
                }
            }
            None => fields.push((u.offset, (u.typ.clone(), u.size))),
        }
    }
    if fields.len() < MIN_FIELDS {
        return Ok(None);
    }
    fields.sort_by_key(|f| f.0);
    let mut layout: Vec<String> = vec![];
    let mut at: i128 = 0;
    for (offset, (typ, size)) in &fields {
        if *offset < at {
            return Ok(None);
        }
        if *offset > at {
            layout.push(format!("char pad_{at:X}[0x{:X}];", offset - at));
        }
        layout.push(format!("{typ} f_{offset:X};"));
        at = offset + size;
    }
    if at < stride {
        layout.push(format!("char pad_{at:X}[0x{:X}];", stride - at));
    }
    let record = format!("__repair_stride_{}", st(base));
    if re(&format!(r"\b{record}\b")).search(&part.clean, 0).is_some() {
        return Ok(None);
    }
    let mut spans: Vec<(usize, usize)> = vec![];
    let mut edits: Edits = vec![];
    let mut take = |start: usize, end: usize, text: String, spans: &mut Vec<(usize, usize)>| {
        spans.push((start, end));
        edits.push((start, end, cs(&text)));
    };
    for u in &uses {
        let through = if group_.iter().any(|g| g.0 == u.pointer) { st(base) } else { format!("(({record} *) {})", st(&u.pointer)) };
        let member = format!("{through}->f_{:X}", u.offset);
        let field_type = &fields.iter().find(|f| f.0 == u.offset).unwrap().1 .0;
        take(u.start, u.end, if *field_type == u.typ { member } else { format!("(*({} *) &{member})", u.typ) }, &mut spans);
    }
    let (decl, init, step) = (base_c.decl, base_c.init, base_c.step);
    let bs = st(base);
    take(decl.0, decl.1, format!("{record} *{bs};"), &mut spans);
    take(init.0, init.1, format!("{bs} = ({record} *) ({});", st(super::csource::strip(&body[init.2 .0..init.2 .1]))), &mut spans);
    take(step.0, step.1, format!("{bs} += 1;"), &mut spans);
    for (far, _) in children {
        let fc = cursor(cursors, far).unwrap();
        for (s, e) in [fc.decl, (fc.init.0, fc.init.1), (fc.step.0, fc.step.1)] {
            let (a, z) = line(body, s, e);
            take(a, z, String::new(), &mut spans);
        }
        let (low, high) = if fc.step.0 <= step.0 { (fc.step.0, step.0) } else { (step.0, fc.step.0) };
        let between = &body[low..high];
        if fc.init.0 < init.1 || between.contains(&'{') || between.contains(&'}') || between.contains(&':') {
            return Ok(None);
        }
    }
    let covered = |p: usize, spans: &[(usize, usize)]| spans.iter().any(|&(s, e)| s <= p && p < e);
    for (far, _) in children {
        let f = esc(far);
        if re(&format!(r"(?<![\w.>]){f}\b")).find_all(body).iter().any(|h| !covered(h[0].unwrap(), &spans)) {
            return Ok(None);
        }
    }
    let after_eq = re(r"[!=]=");
    let before_eq = re(r"[!=]=$");
    let assign_before = re(r"(?:\breturn|(?<![=!<>+\-*/&|^])=)$");
    for hit in re(&format!(r"(?<![\w.>]){b}\b")).find_all(body) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if covered(s, &spans) {
            continue;
        }
        let before = super::pattern_repairs::rstrip(&body[..s]);
        let after = super::pattern_repairs::lstrip(&body[e..]);
        if after_eq.match_at(after, 0).is_some() || before_eq.search(before, 0).is_some() {
            continue;
        }
        if after.first() == Some(&';') && assign_before.search(before, 0).is_some() {
            take(s, e, format!("(void *) {bs}"), &mut spans);
            continue;
        }
        return Ok(None);
    }
    let typedef = format!("typedef struct {{ {} }} {record};\n", layout.join(" "));
    Ok(Some(Built { part: part.clone(), record, typedef, edits }))
}

/// `_definition(source, opening, name)`: the start of the line the definition of `name` begins on.
fn definition(source: &[char], opening: usize, name: &[char]) -> Result<usize, Bail> {
    let region = &source[..opening];
    let at = re(&format!(r"\b{}\s*\(", esc(name))).find_all(region).iter().map(|m| m[0].unwrap()).max().ok_or(Bail)?;
    Ok(source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1))
}

/// `counted_goto_loop(source, name)`: `L: ...; if (c) { goto X; } goto L;` with `X: ...; return v;` as `do`/`while (!c)`.
pub fn counted_goto_loop(source: &[char], name: &[char]) -> Result<Option<Text>, Bail> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    let Some(end) = close(clean, part.opening, '{', '}') else { return Err(Bail) };
    let mut arena = Arena::empty();
    let Ok(top) = arena.parse(clean, part.opening + 1, end.wrapping_sub(1)) else { return Ok(None) };
    let top_list = arena.lists[top].clone();
    let mut labels: Vec<(Text, usize)> = vec![];
    for (i, &s) in top_list.iter().enumerate() {
        if arena.sts[s].kind == "label" {
            let n = arena.sts[s].name.clone().unwrap();
            match labels.iter_mut().find(|l| l.0 == n) {
                Some(l) => l.1 = i,
                None => labels.push((n, i)),
            }
        }
    }
    let mut lists = vec![];
    arena.blocks(top, &mut lists);
    for l in lists {
        let stmts = arena.lists[l].clone();
        for (last, &back) in stmts.iter().enumerate() {
            if arena.sts[back].kind != "goto" || last < 2 {
                continue;
            }
            let Some(loop_) = arena.sts[back].target.clone() else { continue };
            let first = stmts[..last].iter().position(|&s| arena.sts[s].kind == "label" && arena.sts[s].name.as_deref() == Some(&loop_[..]));
            let test = stmts[last - 1];
            let Some(first) = first else { continue };
            if arena.sts[test].kind != "if" || arena.sts[test].other.is_some() {
                continue;
            }
            let then = &arena.lists[arena.sts[test].then.as_ref().unwrap().list];
            if then.len() != 1 || arena.sts[then[0]].kind != "goto" {
                continue;
            }
            let Some(target) = arena.sts[then[0]].target.clone() else { continue };
            let Some(label_at) = labels.iter().find(|l| l.0 == target).map(|l| l.1) else { continue };
            if re(&format!(r"\bgoto\s+{}\s*;", esc(&loop_))).find_all(clean).len() != 1 {
                continue;
            }
            let out: Vec<usize> = top_list[label_at + 1..].to_vec();
            if out.is_empty()
                || out.len() > 4
                || out.iter().any(|&s| arena.sts[s].kind != "simple")
                || !clean[arena.sts[*out.last().unwrap()].start..arena.sts[*out.last().unwrap()].end].starts_with(&cs("return"))
            {
                continue;
            }
            let (start, body_at, body_end) = (arena.sts[stmts[first]].start, arena.sts[stmts[first]].end, arena.sts[test].start);
            let body = &clean[body_at..body_end.max(body_at)];
            if re(r"\b(?:break|continue)\s*;").search(body, 0).is_some() {
                continue;
            }
            let mut outside = clean[..body_at].to_vec();
            outside.extend_from_slice(&clean[body_end.min(clean.len())..]);
            let labels_in: Vec<Text> = re(&format!(r"\b({IDENT})\s*:(?!:)")).find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
            if labels_in.iter().any(|lb| re(&format!(r"\bgoto\s+{}\s*;", esc(lb))).search(&outside, 0).is_some()) {
                continue;
            }
            let (c0, c1) = arena.sts[test].cond.unwrap();
            let condition = super::csource::strip(&clean[c0..c1]).to_vec();
            let reverse = match negate(&condition) {
                Some(t) if !t.is_empty() => t,
                _ => {
                    let mut t = cs("!(");
                    t.extend_from_slice(&condition);
                    t.push(')');
                    t
                }
            };
            let tail: Vec<String> = out.iter().map(|&s| format!("    {}", st(&source[arena.sts[s].start..arena.sts[s].end]))).collect();
            let mut inner: Text = source[body_at..body_end.max(body_at)].to_vec();
            while inner.first() == Some(&'\n') {
                inner.remove(0);
            }
            while inner.last() == Some(&'\n') {
                inner.pop();
            }
            let inner = super::pattern_repairs::rstrip(&inner).to_vec();
            let mut head = source[..start].to_vec();
            while head.last().map_or(false, |&c| c == ' ' || c == '\t') {
                head.pop();
            }
            let mut result = head;
            result.extend(cs("    do {\n"));
            result.extend(inner);
            result.extend(cs("\n    } while ("));
            result.extend(reverse);
            result.extend(cs(&format!(");\n{}", tail.join("\n"))));
            result.extend_from_slice(&source[arena.sts[back].end..]);
            return Ok(Some(result));
        }
    }
    Ok(None)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(built) = record(source, name)? else { return Ok(vec![]) };
    let shift = built.part.opening + 1;
    let mut changes: Edits = built.edits.iter().map(|(s, e, t)| (shift + s, shift + e, t.clone())).collect();
    let at = definition(&built.part.clean, built.part.opening, name)?;
    changes.push((at, at, cs(&built.typedef)));
    let typed = edit(source, &changes);
    let mut result = vec![(FAMILY, typed.clone())];
    if let Some(looped) = counted_goto_loop(&typed, name)? {
        if !looped.is_empty() {
            result.insert(0, (LOOP, looped));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{s, text};
    match name {
        "strided_record_cursor.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        "strided_record_cursor.counted_goto_loop" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match counted_goto_loop(&text(a[0]), &text(a[1])) {
                Ok(Some(t)) => s(&t),
                Ok(None) => "none".into(),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
