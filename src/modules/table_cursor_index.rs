//! table_cursor_index.py: a cursor stepped through a table beside a counter, written as the counter's index into the table.
//! `ni`: an integer literal `int(text, 0)` rejects (a leading-zero decimal) or one beyond `u128`, in a step or an asm immediate.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::pointer_scale_repairs::immediates;
use super::wave3_m_util::{int0, strip, sub};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const ID: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 64000;

fn g(t: &[char]) -> String { t.iter().collect() }

fn size_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" | "unsigned char" | "signed char" | "M2C_UNK8" => 1,
        "s16" | "u16" | "short" | "unsigned short" | "M2C_UNK16" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "long" | "f32" | "float" | "M2C_UNK" | "M2C_UNK32" => 4,
        "s64" | "u64" | "f64" | "double" | "long long" => 8,
        _ => return None,
    })
}

fn norm(text: &[char]) -> String {
    let t = sub(&re(r"\b(?:extern|static|const|volatile|register)\b"), &cs(" "), text, 0);
    let t = sub(&re(r"\s+"), &cs(" "), &t, 0);
    let t: String = g(&t).replace(" *", "*");
    g(strip(&cs(&t)))
}

fn size(kind: &str) -> Option<i128> {
    let k = norm(&cs(kind));
    if k.ends_with('*') { Some(4) } else { size_of(&k) }
}

fn declared(text: &[char], ident: &str) -> Option<(Text, bool)> {
    let m = re_m(&format!(r"(?m)^[ \t]*((?:extern\s+|static\s+)?[A-Za-z_][\w \t]*?[\s\*]+)\b{ident}\s*(\[[^\];]*\])?\s*;")).search(text, 0)?;
    Some((group(text, &m, 1).to_vec(), m[4].is_some()))
}

fn local(text: &[char], ident: &str) -> Option<Caps> {
    re_m(&format!(r"(?m)^[ \t]*([A-Za-z_][\w \t]*?[\s\*]+){ident}\s*;[ \t]*\n?")).search(text, 0)
}

fn index(counter: &str, shift: i32) -> String {
    if shift == 0 { counter.into() } else if shift > 0 { format!("{counter} + {shift}") } else { format!("{counter} - {}", -shift) }
}

fn top_level(body: &[char], position: usize) -> bool {
    let mut depth = 0i32;
    for &c in &body[..position.min(body.len())] { depth += match c { '{' => 1, '}' => -1, _ => 0 }; }
    depth == 0
}

fn jumps(body: &[char]) -> Option<Vec<usize>> {
    let mut labels: Vec<(Text, usize)> = vec![];
    for m in finditer(&re_m(&format!(r"(?m)^[ \t]*({ID})\s*:(?!:)")), body, 0, body.len()) {
        let (name, at) = (group(body, &m, 1).to_vec(), m[0].unwrap());
        if let Some(e) = labels.iter_mut().find(|(n, _)| *n == name) { e.1 = at; } else { labels.push((name, at)); }
    }
    for j in finditer(&re(&format!(r"\bgoto\s+({ID})\s*;")), body, 0, body.len()) {
        let name = group(body, &j, 1);
        let at = labels.iter().find(|(n, _)| n == name).map_or(-1, |(_, a)| *a as isize);
        if at < j[0].unwrap() as isize { return None; }
    }
    Some(labels.into_iter().map(|(_, a)| a).collect())
}

fn stride_of(step: i128, pointee: Option<i128>, imm: &[i128]) -> Option<i128> {
    if pointee == Some(1) { return Some(step); }
    if !imm.is_empty() && imm.contains(&step) && (pointee.map_or(true, |p| p == 0) || !imm.contains(&(step * pointee.unwrap()))) {
        return Some(step);
    }
    match pointee { Some(p) if p != 0 => Some(step * p), _ => None }
}

fn write_pat(c: &str) -> String {
    format!(r"\b{c}\s*(?:(?:[-+*/%|&^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{c}\b")
}

struct Ctx<'a> {
    source: &'a [char],
    clean: &'a [char],
    a: usize,
    b: usize,
    header: &'a [char],
    imm: &'a [i128],
}

#[allow(clippy::too_many_arguments)]
fn edits_of(cx: &Ctx, opening: usize, end: usize, loop_end: usize, tail: &Caps, body: &[char], step: &Caps, counter_step: &Caps,
            start: &Caps, cursor: &str, stride: i128, table: &str, address: bool, counter: &str) -> Result<Vec<Vec<Edit>>, ()> {
    let (clean, a, b) = (cx.clean, cx.a, cx.b);
    let whole = slice(clean, a, b);
    let word = re(&format!(r"\b{cursor}\b"));
    if word.search(slice(clean, loop_end, b), 0).is_some() { return Ok(vec![]); }
    let (ss, se) = (step[0].unwrap(), step[1].unwrap());
    let body_uses: Vec<Caps> = finditer(&word, body, 0, body.len()).into_iter().filter(|m| !(ss <= m[0].unwrap() && m[0].unwrap() < se)).collect();
    let cond = group(&clean[end..], tail, 1).to_vec();
    let cond_uses = finditer(&word, &cond, 0, cond.len());
    let src_part = slice(cx.source, a, b);
    let Some(declaration) = local(src_part, cursor) else { return Ok(vec![]) };
    if body_uses.is_empty() && cond_uses.is_empty() { return Ok(vec![]); }
    if finditer(&word, whole, 0, whole.len()).len() != body_uses.len() + cond_uses.len() + 3 { return Ok(vec![]); }
    let cursor_kind = norm(group(src_part, &declaration, 1));
    if !cursor_kind.ends_with('*') { return Ok(vec![]); }
    let pointee = cursor_kind[..cursor_kind.len() - 1].to_string();
    let Some(stride) = stride_of(stride, size(&pointee), cx.imm) else { return Ok(vec![]) };
    let deref = re(r"(?:^|[-(=,;{}!&|+<>?:~\s])\*\s*$");
    let notderef = re(r"[\w)\]]\s*\*\s*$");
    let written = re(r"\s*(?:(?:[-+*/%|&^]|<<|>>)?=(?!=)|\+\+|--)");
    let taken = re(r"(?:&|\+\+|--)\s*$");
    for (k, use_) in body_uses.iter().map(|u| (true, u)).chain(cond_uses.iter().map(|u| (false, u))) {
        let text: &[char] = if k { body } else { &cond };
        let pre = &text[..use_[0].unwrap()];
        let dereferenced = deref.search(pre, 0).is_some() && notderef.search(pre, 0).is_none();
        if (!dereferenced && written.match_at(&text[use_[1].unwrap()..], 0).is_some()) || taken.search(pre, 0).is_some() { return Ok(vec![]); }
    }
    let mut hay = slice(cx.source, 0, a).to_vec();
    hay.push('\n');
    hay.extend(cx.header);
    let decl = declared(&hay, table);
    let (base, kind): (String, Option<String>) = match &decl {
        Some((t, false)) if address => (format!("&{table}"), Some(norm(t))),
        _ if address => (format!("&{table}"), None),
        Some((t, true)) => (table.to_string(), Some(norm(t))),
        Some((t, _)) if norm(t).ends_with('*') => { let n = norm(t); (table.to_string(), Some(n[..n.len() - 1].to_string())) }
        _ => return Ok(vec![]),
    };
    let element = kind.as_deref().and_then(size);
    let same = kind.as_ref().map_or(false, |k| format!("{k}*") == cursor_kind);
    let cast = |e: String| if same { e } else { format!("(({pointee} *){e})") };
    let mut children = vec![];
    for typed in [true, false] {
        if typed && element != Some(stride) { continue; }
        let mut edits: Vec<Edit> = vec![];
        let mut uses: Vec<(usize, usize, i32)> = body_uses.iter().map(|u| {
            let s = u[0].unwrap();
            (opening + 1 + s, opening + 1 + u[1].unwrap(), (s > ss) as i32 - (s > counter_step[0].unwrap()) as i32)
        }).collect();
        let at = end + tail[2].unwrap();
        uses.extend(cond_uses.iter().map(|u| (at + u[0].unwrap(), at + u[1].unwrap(), 0)));
        for (first, last, shift) in uses {
            let ix = index(counter, shift);
            let expr = if typed { cast(format!("({base} + {ix})")) } else {
                let scaled = if shift != 0 { format!("({ix}) * {stride}") } else { format!("{counter} * {stride}") };
                format!("(({pointee} *)((u8 *){base} + {scaled}))")
            };
            edits.push((first, last, cs(&expr)));
        }
        edits.push((opening + 1 + ss, opening + 1 + se, vec![]));
        edits.push((a + start[0].unwrap(), a + start[1].unwrap(), vec![]));
        edits.push((a + declaration[0].unwrap(), a + declaration[1].unwrap(), vec![]));
        children.push(edits);
    }
    Ok(children)
}

fn walks(cx: &Ctx) -> Result<Vec<Vec<Vec<Edit>>>, ()> {
    let (clean, a, b) = (cx.clean, cx.a, cx.b);
    let region = slice(clean, a, b);
    let mut out = vec![];
    let tail_re = re(r"\s*while\s*\(([^;]*)\)\s*;");
    let step_re = re_m(&format!(r"(?m)^[ \t]*({ID})\s*\+=\s*(0[xX][0-9a-fA-F]+|\d+)\s*;[ \t]*\n?"));
    let cstep_re = re_m(&format!(r"(?m)^[ \t]*({ID})\s*(?:\+=\s*1|\+\+)\s*;[ \t]*\n?"));
    for d in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
        let opening = a + d[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        if end == 0 { continue; }
        let Some(tail) = tail_re.match_at(slice(clean, end, b), 0) else { continue };
        let loop_end = end + tail[1].unwrap();
        let body = slice(clean, opening + 1, end - 1);
        if re(r"\b(?:continue|switch)\b").search(body, 0).is_some() { continue; }
        let Some(js) = jumps(body) else { continue };
        let before = slice(clean, a, a + d[0].unwrap());
        for step in finditer(&step_re, body, 0, body.len()) {
            let cursor = g(group(body, &step, 1));
            let n = int0(group(body, &step, 2))?.ok_or(())?;
            if n > i128::MAX as u128 { return Err(()); }
            let stride = n as i128;
            if stride == 0 || !top_level(body, step[0].unwrap()) { continue; }
            let starts = finditer(&re_m(&format!(r"(?m)^[ \t]*{cursor}\s*=\s*(&\s*)?({ID})\s*;[ \t]*\n?")), before, 0, before.len());
            let Some(start) = starts.last() else { continue };
            let table = g(group(before, start, 2));
            let address = start[2].is_some();
            let between = slice(before, start[1].unwrap(), usize::MAX);
            if re(&format!(r"\b{cursor}\b")).search(between, 0).is_some() { continue; }
            for cs_ in finditer(&cstep_re, body, 0, body.len()) {
                let counter = g(group(body, &cs_, 1));
                if counter == cursor || !top_level(body, cs_[0].unwrap()) { continue; }
                let zero = finditer(&re_m(&format!(r"(?m)^[ \t]*{counter}\s*=\s*0\s*;")), before, 0, before.len());
                let wp = re(&write_pat(&counter));
                let Some(z) = zero.last() else { continue };
                if wp.search(slice(before, z[1].unwrap(), usize::MAX), 0).is_some() { continue; }
                let (lo, hi) = (step[0].unwrap().min(cs_[0].unwrap()), step[1].unwrap().max(cs_[1].unwrap()));
                if js.iter().any(|&l| lo < l && l < hi) { continue; }
                let mut others = slice(body, 0, cs_[0].unwrap()).to_vec();
                others.extend(slice(body, cs_[1].unwrap(), usize::MAX));
                if wp.search(&others, 0).is_some() { continue; }
                let edits = edits_of(cx, opening, end, loop_end, &tail, body, &step, &cs_, start, &cursor, stride, &table, address, &counter)?;
                if !edits.is_empty() { out.push(edits); }
            }
        }
    }
    Ok(out)
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e: Vec<&Edit> = edits.iter().collect();
    e.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)));
    let mut s = source.to_vec();
    for (a, b, t) in e {
        let mut out = slice(&s, 0, *a).to_vec();
        out.extend(t);
        out.extend(slice(&s, *b, usize::MAX));
        s = out;
    }
    s
}

/// `variants(source, name, asm='', header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if source.len() > LIMIT { return Some(vec![]); }
    let Some((a, b)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let imm = immediates(asm)?;
    let cx = Ctx { source, clean: &clean, a, b, header, imm: &imm };
    let walks = walks(&cx).ok()?;
    let mut out: Vec<(Text, Text)> = vec![];
    for choice in 0..2usize {
        let (mut edits, mut used): (Vec<Edit>, Vec<(usize, usize)>) = (vec![], vec![]);
        for children in &walks {
            let pick = &children[choice.min(children.len() - 1)];
            let spans: Vec<(usize, usize)> = pick.iter().map(|(s, e, _)| (*s, *e)).collect();
            if spans.iter().any(|&(s, e)| used.iter().any(|&(us, ue)| s < ue && us < e)) { continue; }
            edits.extend(pick.iter().cloned());
            used.extend(spans);
        }
        if !edits.is_empty() {
            let text = apply(source, &edits);
            let item = (cs("table_cursor_index"), text.clone());
            if text != source && !out.contains(&item) { out.push(item); }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_cursor_index.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
