//! indexed_field_cursor.py: indexed field stores recovered when an m2c record cursor runs beside a counter.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. Complete. `None` (`ni`) only where the Python raises
//! (an `int` beyond `i128`, or `abi_register_names` handing back).
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::mips::abi_register_names;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Option<T>;

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const REG: &str = r"\$\w+";
const SAVED: &str = r"\$s[0-7]";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn split_join(line: &[char]) -> Text {
    line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn has(t: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(t, s)
}

/// `measured_stack_drafts._lines(asm)`.
fn lines_of(asm: &[char]) -> R<Vec<Text>> {
    let named = abi_register_names(asm)?;
    let comments = re(r"/\*.*?\*/|#.*");
    Some(
        super::csource::splitlines(&named)
            .into_iter()
            .map(|raw| strip(&super::csource::sub(&comments, raw, &[])).to_vec())
            .filter(|l| !l.is_empty())
            .collect(),
    )
}

/// `_evidence(asm)`: `(limit, store offsets)`; the outer `None` is a Python exception.
fn evidence(asm: &[char]) -> R<Option<(i128, Vec<i128>)>> {
    if !has(asm, "sltiu") || !has(asm, "bnez") {
        return Some(None);
    }
    let joined: Text = lines_of(asm)?.iter().map(|l| split_join(l)).collect::<Vec<_>>().join(&'\n');
    let lines = super::csource::sub_with(&re_m(r"^addu (\$\w+), (\$\w+), \$zero$"), &joined, |t, m| {
        let mut o = cs("move ");
        o.extend_from_slice(&t[m[2].unwrap()..m[3].unwrap()]);
        o.extend(cs(", "));
        o.extend_from_slice(&t[m[4].unwrap()..m[5].unwrap()]);
        o
    });
    let latch = re_m(&format!(
        r"^addiu (?P<count>{SAVED}), (?P=count), (?:1|0x1)\nsltiu (?P<flag>{REG}), (?P=count), (?P<limit>{NUMBER})\nbnez (?P=flag), (?P<label>\.L\w+)\naddiu (?P<cursor>{SAVED}), (?P=cursor), (?:4|0x4)$"
    ));
    let ng = |t: &[char], m: &[Option<usize>], n: &str| -> Text {
        let k = latch.names[n];
        t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
    };
    for tail in finditer(&latch, &lines, 0, lines.len()) {
        let (count_t, cursor_t) = (ng(&lines, &tail, "count"), ng(&lines, &tail, "cursor"));
        let (count, cursor) = (esc(&count_t), esc(&cursor_t));
        let limit = integer(&ng(&lines, &tail, "limit"))?;
        if count == cursor || !(0 < limit && limit <= 0x7FFF) {
            continue;
        }
        let tail_start = tail[0].unwrap();
        let before = &lines[..tail_start];
        let label_re = re_m(&format!(r"^{}:$", esc(&ng(&lines, &tail, "label"))));
        let Some(label) = label_re.search(before, 0) else { continue };
        let prefix = &lines[..label[0].unwrap()];
        let copied = finditer(&re_m(&format!(r"^move {cursor}, ({SAVED})$")), prefix, 0, prefix.len());
        if copied.len() != 1 || re_m(&format!(r"^move {count}, \$zero$")).search(prefix, 0).is_none() {
            continue;
        }
        let base = esc(group(prefix, &copied[0], 1));
        if base == count || base == cursor {
            continue;
        }
        if re(&format!(r"{cursor}\b")).search(slice_from(prefix, copied[0][1].unwrap()), 0).is_some()
            || re_m(&format!(r"^move {base}, \$a0$")).search(&prefix[..copied[0][0].unwrap()], 0).is_none()
        {
            continue;
        }
        let body = slice(&lines, label[1].unwrap(), tail_start);
        let cursor_re = re(&format!(r"{cursor}\b"));
        let stores: Vec<&[char]> = super::csource::splitlines(body).into_iter().filter(|l| cursor_re.search(l, 0).is_some()).collect();
        let store_re = format!(r"sw {REG}, ({NUMBER})\({cursor}\)");
        let offsets: Vec<Option<Vec<Option<usize>>>> = stores.iter().map(|l| fullmatch(&store_re, l)).collect();
        let read = re_m(&format!(
            r"^lw (?P<table>{REG}), (?:0|0x0)?\({base}\)\nsll (?P<index>{REG}), {count}, (?:2|0x2)\naddu (?P=index), (?P=index), (?P=table)\nlw {REG}, (?:0|0x0)?\((?P=index)\)$"
        ));
        if read.search(body, 0).is_some() && offsets.len() >= 2 && offsets.iter().all(|o| o.is_some()) {
            let mut out = vec![];
            for (l, o) in stores.iter().zip(&offsets) {
                out.push(integer(group(l, o.as_ref().unwrap(), 1))?);
            }
            return Some(Some((limit, out)));
        }
    }
    Some(None)
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Some(evidence(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='')`: `Some(None)` is Python's `None`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    if !has(source, "M2C_FIELD") {
        return Some(None);
    }
    let Some(target) = evidence(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let body_all = part.body();
    if re(r"\b(?:volatile|asm|__asm__|goto|continue)\b").search(body_all, 0).is_some() {
        return Some(None);
    }
    let clean = &part.clean;
    let sig_text = &clean[..part.opening];
    let signature = re(&format!(r"\bvoid\s+{}\(void \*({IDENT}), void \*{IDENT}\)\s*$", esc(name))).search(sig_text, 0);
    let loops = finditer(&re(r"\bdo\s*\{"), body_all, 0, body_all.len());
    let (Some(signature), true) = (signature, loops.len() == 1) else { return Some(None) };
    let opening = part.opening + loops[0][1].unwrap();
    let Some(end) = close(clean, opening, '{', '}').filter(|e| *e != 0) else { return Some(None) };
    let after = slice(clean, end, part.end);
    let Some(tail) = re(&format!(r"\s*while \(({IDENT}) < ({NUMBER})\);")).match_at(after, 0) else { return Some(None) };
    if integer(group(after, &tail, 2))? != target.0 {
        return Some(None);
    }
    let base = group(sig_text, &signature, 1).to_vec();
    let count = group(after, &tail, 1).to_vec();
    let (b, c) = (esc(&base), esc(&count));
    let inner = slice(clean, opening + 1, end - 1);
    let Some(growth) = re_m(&format!(r"^[ \t]*{c} \+= 1;\n([ \t]*({IDENT}) \+= 4;\n)\s*\Z")).search(inner, 0) else { return Some(None) };
    let cursor = group(inner, &growth, 2).to_vec();
    if cursor == base || cursor == count {
        return Some(None);
    }
    let k = esc(&cursor);
    let prefix = slice(clean, part.opening + 1, opening);
    let setup = re_m(&format!(r"^[ \t]*{c} = 0;\n([ \t]*{k} = {b};\n)")).search(prefix, 0);
    let declaration = re_m(&format!(r"^[ \t]*void \*{k};\n")).search(prefix, 0);
    let (Some(setup), Some(declaration), true) = (setup, declaration, re(&format!(r"\bu32 {c};")).search(prefix, 0).is_some()) else { return Some(None) };
    let body_start = opening + 1;
    let body = slice(clean, body_start, body_start + growth[0].unwrap());
    let fields = finditer(&re(&format!(r"\bM2C_FIELD\({k}, s32 \*, ({NUMBER})\)(?= =)")), body, 0, body.len());
    let mut got = vec![];
    for m in &fields {
        got.push(integer(group(body, m, 1))?);
    }
    if got != target.1 {
        return Some(None);
    }
    if re(&format!(r"\b{k}\b")).find_all(body_all).len() != fields.len() + 3 {
        return Some(None);
    }
    let changed = re(&format!(
        r"(?:&\s*(?:\(\s*)*|\+\+\s*|--\s*)\b(?:{b}|{c})\b|\b(?:{b}|{c})\s*(?:\+\+|--|(?:[+*/%&|^-]|<<|>>)?=(?!=))"
    ));
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    if changed.search(body, 0).is_some()
        || changed.search(slice_from(prefix, setup[1].unwrap()), 0).is_some()
        || re_m(&format!(r"^\s*#\s*define\s+(?:{b}|{c}|{k})\b")).search(&ctx, 0).is_some()
    {
        return Some(None);
    }
    let start = part.opening + 1;
    let (ds, de) = span(&declaration, 0);
    let (is, ie) = span(&setup, 1);
    let (gs, ge) = span(&growth, 1);
    let mut edits = vec![(start + ds, start + de, vec![]), (start + is, start + ie, vec![]), (body_start + gs, body_start + ge, vec![])];
    for m in &fields {
        let (s, e) = span(m, 0);
        edits.push((body_start + s, body_start + e, cs(&format!("M2C_FIELD({}, s32 *, {} * 4 + {})", st(&base), st(&count), st(group(body, m, 1))))));
    }
    let untyped = finditer(&re(&format!(r"(?<== )\*\(\({c} \* 4\) \+ M2C_FIELD\({b}, void \*\*, 0\)\)(?=;)")), body, 0, body.len());
    if untyped.len() > 1 {
        return Some(None);
    }
    if let Some(u) = untyped.first() {
        let at = body_start + u[0].unwrap() + 1;
        edits.push((at, at, cs("(s32 *)")));
    }
    Some(Some(edit(source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_field_cursor.applies" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(applies(&text(a[0])).map_or("ni".into(), b))
        }
        "indexed_field_cursor.rewrite" => {
            if a.len() < 3 || a[..3].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |x| opt(x, |t| s(&t))))
        }
        _ => None,
    }
}
