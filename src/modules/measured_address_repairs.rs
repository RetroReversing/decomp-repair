//! measured_address_repairs.py: address edits backed by a paired MIPS relocation, add, or store mismatch.
//! `symbols` is the real [`SymbolTable`] (the generator builds the same table on the Python side from
//! `[name, address, size, kind]` rows). A Python exception (`int` refusing a literal) is `ni`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{calls, edit, integer, view, View, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{close_paren, finditer, re, re_m};
use super::symbols::{auto_name_rx, SymbolTable};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);

const REG: &str = r"\$\w+";
const DATA: &str = r"D_[0-9A-Fa-f]{8}";
const LITERAL: &str = r"(?<![\w.])(?<![eE][-+])(0[xX][0-9a-fA-F]+|\d+)([uUlL]*)(?![\w.])";

fn pat(p: &str) -> String {
    p.replace("@F", r"@I(?:[+-]0x[0-9a-fA-F]+)?")
        .replace("@I", IDENT)
        .replace("@N", NUMBER)
        .replace("@R", REG)
        .replace("@D", DATA)
        .replace("@L", LITERAL)
}

fn rp(p: &str) -> Regex {
    re(&pat(p))
}

fn full(p: &str) -> Regex {
    re(&format!("(?:{})\\Z", pat(p)))
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    txt(&escape(t))
}

struct M<'a> {
    r: &'a Regex,
    t: &'a [char],
    m: Hit,
}

impl<'a> M<'a> {
    fn new(r: &'a Regex, t: &'a [char], m: Hit) -> Self {
        M { r, t, m }
    }
    fn n(&self, k: &str) -> Option<&'a [char]> {
        self.i(*self.r.names.get(k).unwrap())
    }
    fn nn(&self, k: &str) -> &'a [char] {
        self.n(k).unwrap()
    }
    fn i(&self, i: usize) -> Option<&'a [char]> {
        match (self.m[2 * i], self.m[2 * i + 1]) {
            (Some(a), Some(b)) => Some(&self.t[a..b]),
            _ => None,
        }
    }
    fn g(&self, i: usize) -> &'a [char] {
        self.i(i).unwrap()
    }
    fn span_n(&self, k: &str) -> (usize, usize) {
        let i = *self.r.names.get(k).unwrap();
        (self.m[2 * i].unwrap(), self.m[2 * i + 1].unwrap())
    }
    fn start(&self) -> usize {
        self.m[0].unwrap()
    }
    fn end(&self) -> usize {
        self.m[1].unwrap()
    }
}

fn fm<'a>(r: &'a Regex, t: &'a [char]) -> Option<M<'a>> {
    r.match_at(t, 0).map(|m| M::new(r, t, m))
}

fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn words(t: &[char]) -> Text {
    let mut out = vec![];
    let mut first = true;
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !first {
            out.push(' ');
        }
        first = false;
        out.extend_from_slice(w);
    }
    out
}

fn auto() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(auto_name_rx)
}

fn cut(t: &[char], n: usize) -> &[char] {
    &t[..n.min(t.len())]
}

/// `address(reference, symbols)`.
pub fn address(reference: &[char], symbols: &SymbolTable) -> R<Option<i128>> {
    let r = full(r"(@I)([+-]0x[0-9a-fA-F]+)?");
    let m = fm(&r, reference).ok_or(())?;
    let Some(base) = symbols.resolve(auto(), &txt(m.g(1))) else { return Ok(None) };
    let off = match m.i(2) {
        Some(o) => {
            let (neg, digits) = if o[0] == '-' { (true, &o[1..]) } else { (false, &o[1..]) };
            let v = int(digits)?;
            if neg { -v } else { v }
        }
        None => 0,
    };
    Ok(Some(base + off))
}

type Change = (usize, Text, Text, Text);

/// `relocation_pairs(changes, symbols)`: the one `(old address, new symbol)` all the pairs agree on.
pub fn relocation_pairs(changes: &[Change], symbols: &SymbolTable) -> R<Option<(i128, Text)>> {
    if !(2..=6).contains(&changes.len()) || changes.len() % 2 != 0 {
        return Ok(None);
    }
    let high_re = full(r"lui\s+(@R),\s*%hi\((@F)\)");
    let low_re = full(r"addiu\s+(@R),\s*(@R),\s*%lo\((@F)\)");
    let data_re = full(r"@D");
    let mut pairs: Vec<(i128, Text)> = vec![];
    for k in (0..changes.len()).step_by(2) {
        let (i, hm, left, right) = &changes[k];
        let (j, lm, left_lo, right_lo) = &changes[k + 1];
        if *j != i + 1 || hm != &['i'] || lm != &['i'] {
            return Ok(None);
        }
        let (h, old_h) = (fm(&high_re, left), fm(&high_re, right));
        let (l, old_l) = (fm(&low_re, left_lo), fm(&low_re, right_lo));
        let (Some(h), Some(old_h), Some(l), Some(old_l)) = (h, old_h, l, old_l) else { return Ok(None) };
        if fm(&data_re, h.g(2)).is_none()
            || (h.g(1), h.g(1), h.g(2)) != (l.g(1), l.g(2), l.g(3))
            || (old_h.g(1), old_h.g(1), old_h.g(2)) != (old_l.g(1), old_l.g(2), old_l.g(3))
            || h.g(1) != old_h.g(1)
        {
            return Ok(None);
        }
        let target = symbols.get_name(&txt(h.g(2)));
        let old_address = address(old_h.g(2), symbols)?;
        let ok = target.is_some_and(|t| t.kind == "data" || t.kind == "bss");
        let (Some(target), Some(old_address)) = (target, old_address) else { return Ok(None) };
        if !ok || old_address == target.address {
            return Ok(None);
        }
        let item = (old_address, h.g(2).to_vec());
        if !pairs.contains(&item) {
            pairs.push(item);
        }
    }
    Ok(if pairs.len() == 1 { pairs.pop() } else { None })
}

/// `relocation_binding(source, header, part, rows, changes, symbols)`.
pub fn relocation_binding(source: &[char], header: &[char], part: &View, rows: &[Row], changes: &[Change], symbols: Option<&SymbolTable>) -> R<Option<Text>> {
    let Some(symbols) = symbols else { return Ok(None) };
    let Some((old_address, target)) = relocation_pairs(changes, symbols)? else { return Ok(None) };
    let refs_re = rp(r"%(?:hi|lo)\((@F)\)");
    for (marker, _, candidate) in rows {
        if marker == &[' '] {
            for m in finditer(&refs_re, candidate, 0, candidate.len()) {
                let r = &candidate[m[2].unwrap()..m[3].unwrap()];
                if address(r, symbols)? == Some(old_address) {
                    return Ok(None);
                }
            }
        }
    }
    let extern_re = rp(r"\bextern\s+(?P<type>@I(?:[ \t]+@I)*)[ \t]+(?P<name>@D)\s*(?P<array>\[\s*\])?\s*;");
    let mut declarations: Vec<Hit> = vec![];
    for m in finditer(&extern_re, &part.clean, 0, part.opening) {
        let d = M::new(&extern_re, &part.clean, m.clone());
        let name = d.nn("name");
        if symbols.resolve(auto(), &txt(name)) == Some(old_address)
            && re(&format!(r"\b{}\b", txt(name))).search(part.body(), 0).is_some()
        {
            declarations.push(m);
        }
    }
    if declarations.len() != 1 {
        return Ok(None);
    }
    let decl = M::new(&extern_re, &part.clean, declarations.remove(0));
    let old = decl.nn("name");
    let old_token = format!(r"\b{}\b", txt(old));
    let hb = blank(header);
    let both: Text = [&part.clean[..], &['\n'][..], &hb].concat();
    let t = txt(&target);
    let body = part.body();
    let n_clean = finditer(&re(&old_token), &part.clean, 0, part.clean.len()).len();
    let n_body = finditer(&re(&old_token), body, 0, body.len()).len();
    if re(r"\b(?:const|volatile)\b").search(decl.nn("type"), 0).is_some()
        || re(&old_token).search(&hb, 0).is_some()
        || re(&format!(r"\b{t}\b")).search(&both, 0).is_some()
        || n_clean != n_body + 1
        || re(&format!(r"\b{}\s*(?:=(?!=)|\+\+|--|\s*\+=|\s*-=)", txt(old))).search(body, 0).is_some()
    {
        return Ok(None);
    }
    let uses = finditer(&re(&old_token), body, 0, body.len());
    let amp = re(r"(?&)\s*$");
    if decl.n("array").is_none()
        && uses.iter().any(|u| {
            let s = u[0].unwrap();
            amp.search(&body[s.saturating_sub(12)..s], 0).is_none()
        })
    {
        return Ok(None);
    }
    let (n0, n1) = decl.span_n("name");
    let mut edits = vec![(n0, n1, target.clone())];
    for u in &uses {
        edits.push((part.opening + 1 + u[0].unwrap(), part.opening + 1 + u[1].unwrap(), target.clone()));
    }
    Ok(Some(edit(source, &edits)))
}

fn addu() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:addu\s+(\$\w+)\s*,\s*(\$\w+)\s*,\s*(\$\w+))\Z"))
}

/// `address_add(source, part, left, right)`.
pub fn address_add(source: &[char], part: &View, left: &[char], right: &[char]) -> R<Vec<Text>> {
    let (Some(a), Some(b)) = (fm(addu(), left), fm(addu(), right)) else { return Ok(vec![]) };
    if a.g(2) == a.g(3) || (a.g(1), a.g(2), a.g(3)) != (b.g(1), b.g(3), b.g(2)) {
        return Ok(vec![]);
    }
    let mut result: Vec<Text> = vec![];
    let raw = rp(r"\(\s*(?:u8|s8|u16|s16|u32|s32)\s*\*\s*\)\s*\(\s*(?P<sum>(?P<base>@D)\s*\+\s*(?P<index>@I)\s*\*\s*(?P<step>@L))\s*\)");
    let head = &part.clean[..part.opening];
    for m in finditer(&raw, &part.clean, part.opening + 1, part.end) {
        let h = M::new(&raw, &part.clean, m);
        let (base, index, step) = (txt(h.nn("base")), txt(h.nn("index")), h.nn("step"));
        if [2, 4, 8, 16, 32].contains(&int(step)?)
            && re(&format!(r"\bextern\s+(?:s32|u32|int)\s+{base}\s*;")).search(head, 0).is_some()
            && re(&format!(r"\b(?:s32|u32|s16|u16|int)\s+{index}\s*;")).search(part.body(), 0).is_some()
        {
            let (s0, s1) = h.span_n("sum");
            result.push(edit(source, &[(s0, s1, cs(&format!("{index} * {} + {base}", txt(step))))]));
        }
    }
    let byte = rp(r"\breturn\s+(?P<sum>(?P<base>@I)\s*\+\s*(?P<offset>\(\s*@I\s*<<\s*[1-5]\s*\)))\s*;");
    if rp(r"\bvoid\s*\*\s*@I\s*\([^;{}]*\)\s*$").search(head, 0).is_some() {
        for m in finditer(&byte, &part.clean, part.opening + 1, part.end) {
            let h = M::new(&byte, &part.clean, m);
            let base = txt(h.nn("base"));
            if re(&format!(r"\b(?:u8|s8|char)\s*\*\s*{base}\s*=")).search(part.body(), 0).is_some() {
                let (s0, s1) = h.span_n("sum");
                result.push(edit(source, &[(s0, s1, cs(&format!("(void *)({} + (unsigned int){base})", txt(h.nn("offset")))))]));
            }
        }
    }
    let index = rp(r"(?&)\s*(?P<base>@I)\s*\[\s*(?P<index>\(\s*(?:u8|s8|u16|s16)\s*\)\s*@I)\s*\]");
    for m in finditer(&index, &part.clean, part.opening + 1, part.end) {
        let h = M::new(&index, &part.clean, m);
        let base = txt(h.nn("base"));
        let decl = rp(&format!(r"\b(@I)\s*\*\s*\*\s*{base}\s*="));
        let body = part.body();
        let ds = finditer(&decl, body, 0, body.len());
        if ds.len() == 1 {
            let ty = txt(&body[ds[0][2].unwrap()..ds[0][3].unwrap()]);
            let replacement = format!("({ty} **)(((unsigned int){} * sizeof(*{base})) + (unsigned int){base})", txt(h.nn("index")));
            result.push(edit(source, &[(h.start(), h.end(), cs(&replacement))]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    for r in result {
        if !seen.contains(&r) {
            seen.push(r);
        }
    }
    seen.truncate(3);
    Ok(seen)
}

fn masked_loop_address(part: &View, rows: &[Row], change: &Change) -> R<Option<Text>> {
    let (i, _, left, right) = change;
    let (target, candidate) = (fm(addu(), left), fm(addu(), right));
    let (Some(target), Some(candidate)) = (target, candidate) else { return Ok(None) };
    if *i < 2 || target.g(2) == target.g(3) {
        return Ok(None);
    }
    let (dest, offset, base) = (target.g(1), target.g(2), target.g(3));
    if (candidate.g(1), candidate.g(2), candidate.g(3)) != (dest, base, offset) {
        return Ok(None);
    }
    let (mask, shift) = (&rows[i - 2], &rows[i - 1]);
    for (mark, a, b) in [mask, shift] {
        if mark != &[' '] || a != b {
            return Ok(None);
        }
    }
    let ir = esc(offset);
    let bound = full(&format!(r"andi {ir}, @R, (@N)"));
    let scale = full(&format!(r"sll {ir}, {ir}, ([1-5])"));
    let (bound_m, scale_m) = (fm(&bound, &mask.1), fm(&scale, &shift.1));
    let Some(bound_m) = bound_m else { return Ok(None) };
    let bv = int(bound_m.g(1))?;
    let Some(scale_m) = scale_m.filter(|_| bv == 255 || bv == 65535) else { return Ok(None) };
    let shift_n: u32 = txt(scale_m.g(1)).parse().map_err(|_| ())?;
    let mut edits = vec![];
    let body = part.body();
    let pat_ = rp(r"\b(?P<dst>@I)\s*=\s*(?P<sum>(?P<byteoffset>\(\(@I & (?P<mask>@N)\) \* (?P<step>@N)\)) \+ (?P<base>@I))\s*;");
    for m in finditer(&pat_, body, 0, body.len()) {
        let h = M::new(&pat_, body, m);
        if int(h.nn("mask"))? != bv || int(h.nn("step"))? != (1i128 << shift_n) {
            continue;
        }
        let base = txt(h.nn("base"));
        let dst = txt(h.nn("dst"));
        if rp(&format!(r"\bvoid\s*\*\s*{base}\s*(?=[,)])")).search(&part.clean[..part.opening], 0).is_none() {
            continue;
        }
        if rp(&format!(r"\bvoid\s*\*\s*{dst}\s*;")).search(&body[..h.start()], 0).is_none() {
            continue;
        }
        if rp(&format!(r"\b@I[\s*]+{base}\s*(?=[=;,)\[])")).search(body, 0).is_some() {
            continue;
        }
        let (s, e) = h.span_n("sum");
        let off = part.opening + 1;
        if part.source[off + s..off + e] == *h.nn("sum") {
            edits.push((off + s, off + e, cs(&format!("(void *)({} + (u32){base})", txt(h.nn("byteoffset"))))));
        }
    }
    Ok(if edits.len() == 1 { Some(edit(&part.source, &edits)) } else { None })
}

fn reciprocal_links(source: &[char], part: &View, changes: &[Change]) -> R<Option<Text>> {
    let (i, _, left, right) = &changes[0];
    let (j, _, left_next, right_next) = &changes[1];
    let store = full(r"sw\s+(@R),\s*(-?(?:0x[0-9a-f]+|\d+))?\((@R)\)");
    let (a, b) = (fm(&store, left), fm(&store, left_next));
    if *j != i + 1 || (left, left_next) != (right_next, right) {
        return Ok(None);
    }
    let (Some(a), Some(b)) = (a, b) else { return Ok(None) };
    if a.g(3) != b.g(3) || a.i(2) == b.i(2) || ["$sp", "$fp", "$s8", "$gp"].contains(&txt(a.g(3)).as_str()) {
        return Ok(None);
    }
    let item = r"(?P<array>@I)\s*\[\s*(?P<index>@I)\s*\]";
    let previous = r"(?P=array)\s*\[\s*(?P=index)\s*-\s*1\s*\]";
    let current = r"(?P=array)\s*\[\s*(?P=index)\s*\]";
    let p = rp(&format!(
        r"(?P<prev>\b{item}\s*\.\s*prev\s*=\s*&\s*{previous}\s*;)(?P<gap>\s*)(?P<next>{previous}\s*\.\s*next\s*=\s*&\s*{current}\s*;)"
    ));
    let sites = finditer(&p, &part.clean, part.opening + 1, part.end);
    if sites.len() != 1 {
        return Ok(None);
    }
    let h = M::new(&p, &part.clean, sites[0].clone());
    let whole = &source[h.start()..h.end()];
    if re(r"/[*/]").search(whole, 0).is_some() {
        return Ok(None);
    }
    let (n0, n1) = h.span_n("next");
    let (p0, p1) = h.span_n("prev");
    let mut new: Text = source[n0..n1].to_vec();
    new.extend_from_slice(h.nn("gap"));
    new.extend_from_slice(&source[p0..p1]);
    Ok(Some(edit(source, &[(h.start(), h.end(), new)])))
}

fn saved_global_call_offset(part: &View, header: &[char], rows: &[Row], change: &Change) -> R<Option<Text>> {
    let (i, _, left, right) = change;
    let step = full(r"addiu \$a0, (?P<reg>\$s[0-7]), (?P<off>-?@N)");
    let (want, have) = (fm(&step, left), fm(&step, right));
    let (Some(want), Some(have)) = (want, have) else { return Ok(None) };
    if *i < 3 || want.nn("reg") != have.nn("reg") {
        return Ok(None);
    }
    let signed = |m: &M| -> R<i128> {
        let off = m.nn("off");
        let neg = off.first() == Some(&'-');
        let digits: &[char] = if neg { &off[1..] } else { off };
        Ok(int(digits)? * if neg { -1 } else { 1 })
    };
    let (target, candidate) = (signed(&want)?, signed(&have)?);
    if target == 0 || candidate != 4 * target {
        return Ok(None);
    }
    let (marker, target_call, candidate_call) = &rows[i - 1];
    let callee_re = full(r"jal (@I)");
    let Some(callee) = fm(&callee_re, target_call) else { return Ok(None) };
    if marker != &[' '] || target_call != candidate_call {
        return Ok(None);
    }
    let reg = txt(want.nn("reg"));
    let register = esc(want.nn("reg"));
    let binding = full(&format!(r"addiu {register}, {register}, %lo\((?P<base>@I)\)"));
    let mut base_name: Option<Text> = None;
    let mut j = *i as isize - 2;
    let stop = (*i).saturating_sub(12) as isize;
    let stop = stop.max(0);
    let follow = re(&format!(r"(?:b\w*|j|jr|jalr)\s|\w+ {register},"));
    while j > stop {
        let op = &rows[j as usize].1;
        if let Some(anchor) = fm(&binding, op) {
            let b = anchor.nn("base").to_vec();
            let high = cs(&format!("lui {reg}, %hi({})", txt(&b)));
            let prev = &rows[j as usize - 1];
            let cur = &rows[j as usize];
            if (prev.0.as_slice(), &prev.1, &prev.2) != (&[' '][..], &high, &high) || (cur.0.as_slice(), &cur.1, &cur.2) != (&[' '][..], op, op) {
                return Ok(None);
            }
            base_name = Some(b);
            break;
        }
        if follow.match_at(op, 0).is_some() {
            return Ok(None);
        }
        j -= 1;
    }
    let Some(base) = base_name else { return Ok(None) };
    let b = txt(&base);
    if re(&format!(r"\bextern\s+M2C_UNK\s+{b}\s*;")).search(&part.clean[..part.opening], 0).is_none()
        || re(&format!(r"\b{b}\b")).search(&blank(header), 0).is_some()
        || rp(&format!(r"\b@I[\s*]+{b}\s*(?=[=;,)\[])")).search(&part.clean[part.opening..part.end], 0).is_some()
    {
        return Ok(None);
    }
    let mut matches = vec![];
    let expr_re = full(&format!(r"\s*(?P<base>(?&)\s*{b})\s*(?P<sign>[+-])\s*(?P<offset>@N)\s*"));
    for (start, end) in calls(part, callee.g(1)) {
        let actual = &part.clean[start..end];
        let Some(expr) = fm(&expr_re, actual) else { continue };
        if part.source[start..end] != *actual {
            continue;
        }
        let offset = int(expr.nn("offset"))?;
        if (if expr.nn("sign") == ['+'] { offset } else { -offset }) == target {
            let at = start + expr.span_n("base").0;
            matches.push((at, at, cs("(u8 *)")));
        }
    }
    Ok(if matches.len() == 1 { Some(edit(&part.source, &matches)) } else { None })
}

fn copy_cursor_address(part: &View, rows: &[Row], change: &Change) -> R<Option<Text>> {
    let (i, _, wanted, current) = change;
    let (a, b) = (fm(addu(), wanted), fm(addu(), current));
    if *i < 2 || i + 3 >= rows.len() {
        return Ok(None);
    }
    let (Some(a), Some(b)) = (a, b) else { return Ok(None) };
    let (dest, index, base) = (a.g(1), a.g(2), a.g(3));
    if index != dest || base == dest || (b.g(1), b.g(2), b.g(3)) != (dest, base, index) {
        return Ok(None);
    }
    let shift = full(&format!(r"sll {}, \$a1, 1", esc(index)));
    if fm(&shift, &rows[i - 1].1).is_none() || rows[i - 1].1 != rows[i - 1].2 {
        return Ok(None);
    }
    let mut offsets: Vec<i128> = vec![];
    let read_re = full(&format!(r"lhu (@R), (@N)?\({}\)", esc(base)));
    let write_re = full(&format!(r"sh (@R), (@N)?\({}\)", esc(dest)));
    for (load_i, store_i) in [(i - 2, i + 1), (i + 2, i + 3)] {
        let (load, store) = (&rows[load_i].1, &rows[store_i].1);
        if *load != rows[load_i].2 || *store != rows[store_i].2 {
            return Ok(None);
        }
        let (read, write) = (fm(&read_re, load), fm(&write_re, store));
        let (Some(read), Some(write)) = (read, write) else { return Ok(None) };
        if read.g(1) != write.g(1) {
            return Ok(None);
        }
        let ro = read.i(2).map_or(Ok(0), |x| int(x))?;
        let wo = write.i(2).map_or(Ok(0), |x| int(x))?;
        if ro != wo {
            return Ok(None);
        }
        offsets.push(ro);
    }
    let sig = rp(r"\bvoid\s*\*\s*(?P<base>@I)\s*,\s*s32\s+(?P<index>@I)\s*\)\s*$");
    let head = &part.clean[..part.opening];
    let Some(sm) = sig.search(head, 0) else { return Ok(None) };
    let s = M::new(&sig, head, sm);
    let (base, index) = (txt(s.nn("base")), txt(s.nn("index")));
    let cursor_re = rp(&format!(r"\b(?P<cursor>@I) = (?P<sum>\({index} \* 2\) \+ {base});"));
    let mut hits: Vec<(usize, usize, Text)> = vec![];
    for m in finditer(&cursor_re, &part.clean, part.opening + 1, part.end) {
        let h = M::new(&cursor_re, &part.clean, m);
        let cursor = txt(h.nn("cursor"));
        if rp(&format!(r"\bvoid\s*\*\s*{cursor}\s*;")).search(part.body(), 0).is_none() {
            continue;
        }
        let field = rp(&format!(r"M2C_FIELD\({cursor}, u16 \*, (@N)\) = (?:\(u16\) )?M2C_FIELD\({base}, u16 \*, \1\);"));
        let mut copied: Vec<i128> = vec![];
        for m2 in finditer(&field, &part.clean, h.end(), part.end) {
            let v = int(&part.clean[m2[2].unwrap()..m2[3].unwrap()])?;
            if !copied.contains(&v) {
                copied.push(v);
            }
        }
        if offsets.iter().all(|o| copied.contains(o)) {
            let (s0, s1) = h.span_n("sum");
            hits.push((s0, s1, cs(&format!("(void *)({index} * 2 + (u32){base})"))));
        }
    }
    Ok(if hits.len() == 1 { Some(edit(&part.source, &hits)) } else { None })
}

/// `variants(source, name, header, rows, symbols=None)`; `None` is `ni` (Python raises).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], symbols: Option<&SymbolTable>) -> Option<Vec<(String, Text)>> {
    run(source, name, header, rows, symbols).ok()
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[Row], symbols: Option<&SymbolTable>) -> R<Vec<(String, Text)>> {
    let changes: Vec<Change> = rows
        .iter()
        .enumerate()
        .filter(|(_, (m, _, _))| m != &[' '])
        .map(|(i, (m, l, r))| (i, m.clone(), l.clone(), r.clone()))
        .collect();
    if !(1..=6).contains(&changes.len()) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let one = |f: &str, t: Text| vec![(f.to_string(), t)];
    if changes.len() == 1 {
        if let Some(c) = saved_global_call_offset(&part, header, rows, &changes[0])?.filter(|t| !t.is_empty()) {
            return Ok(one("measured_saved_global_call_offset", c));
        }
        if let Some(c) = copy_cursor_address(&part, rows, &changes[0])?.filter(|t| !t.is_empty()) {
            return Ok(one("measured_copy_cursor_address", c));
        }
        if let Some(c) = masked_loop_address(&part, rows, &changes[0])?.filter(|t| !t.is_empty()) {
            return Ok(one("measured_masked_loop_address", c));
        }
        let (_, _, l, r) = &changes[0];
        return Ok(address_add(source, &part, l, r)?.into_iter().map(|c| ("measured_address_add".to_string(), c)).collect());
    }
    if let Some(c) = relocation_binding(source, header, &part, rows, &changes, symbols)?.filter(|t| !t.is_empty()) {
        return Ok(one("measured_relocation_binding", c));
    }
    if changes.len() == 2 {
        if let Some(c) = reciprocal_links(source, &part, &changes)?.filter(|t| !t.is_empty()) {
            return Ok(one("measured_link_store_order", c));
        }
    }
    Ok(vec![])
}

fn offset_high() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| full(r"lui (?P<reg>@R), %hi\((?P<base>@I) \+ (?P<off>@N)\)"))
}

fn offset_low() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| full(r"addiu (?P<reg>@R), (?P=reg), %lo\((?P<base>@I) \+ (?:(?P<plain>@N)|\((?P<masked>@N) & 0xFFFF\))\)"))
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == n.as_slice())
}

pub type Pair = (Text, Text, i128);

pub fn offset_pairs(asm: &[char]) -> R<(Vec<Text>, Vec<Pair>)> {
    if !contains(asm, "%hi(") || !contains(asm, "%lo(") || !contains(asm, " + ") {
        return Ok((vec![], vec![]));
    }
    let rows = lines_of(asm).ok_or(())?;
    let lines: Vec<Text> = rows
        .iter()
        .filter(|l| !(l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel "))))
        .map(|l| words(l))
        .collect();
    let mut pairs: Vec<Pair> = vec![];
    for i in 0..lines.len().saturating_sub(1) {
        let Some(high) = fm(offset_high(), &lines[i]) else { continue };
        let second = if lines[i + 1].starts_with(&cs("jal ")) { i + 2 } else { i + 1 };
        let low = if second < lines.len() { fm(offset_low(), &lines[second]) } else { None };
        let Some(low) = low else { continue };
        if (high.nn("reg"), high.nn("base")) == (low.nn("reg"), low.nn("base")) {
            let h = int(high.nn("off"))?;
            let l = int(low.n("plain").or(low.n("masked")).unwrap())?;
            if h == l {
                let p = (high.nn("reg").to_vec(), high.nn("base").to_vec(), h);
                if !pairs.contains(&p) {
                    pairs.push(p);
                }
            }
        }
    }
    Ok((lines, pairs))
}

fn indexed_word_pairs(lines: &[Text]) -> R<Vec<(Text, i128)>> {
    let mut pairs: Vec<(Text, i128)> = vec![];
    for i in 0..lines.len().saturating_sub(2) {
        let Some(top) = fm(offset_high(), &lines[i]) else { continue };
        let base = esc(top.nn("reg"));
        let add = full(&format!(r"addu {base}, {base}, (?P<index>\$\w+)"));
        let bottom = full(&format!(r"lw @R, %lo\((@I) \+ (?:(?P<plain>@N)|\((?P<masked>@N) & 0xFFFF\))\)\({base}\)"));
        let (Some(add), Some(bottom)) = (fm(&add, &lines[i + 1]), fm(&bottom, &lines[i + 2])) else { continue };
        if add.nn("index") == top.nn("reg") || top.nn("base") != bottom.g(1) {
            continue;
        }
        if int(top.nn("off"))? != int(bottom.n("plain").or(bottom.n("masked")).unwrap())? {
            continue;
        }
        let index = esc(add.nn("index"));
        let boundary = re(r"^(?:[bj]\w*\s|\.L)");
        let def = re(&format!(r"\w+ {index},"));
        let sll = full(&format!(r"sll {index}, {index}, (?:2|0x2)"));
        for previous in lines[i.saturating_sub(12)..i].iter().rev() {
            if boundary.match_at(previous, 0).is_some() {
                break;
            }
            if def.match_at(previous, 0).is_some() {
                if sll.match_at(previous, 0).is_some() {
                    let p = (top.nn("base").to_vec(), int(top.nn("off"))?);
                    if !pairs.contains(&p) {
                        pairs.push(p);
                    }
                }
                break;
            }
        }
    }
    Ok(pairs)
}

fn indexed_word_offset(part: &View, header: &[char], pairs: &[(Text, i128)]) -> R<Option<Text>> {
    let deref_re = rp(r"\*\(&(?P<base>@I) \+ (?P<off>@N) \+ \(");
    let mut hits: Vec<(usize, usize, Text)> = vec![];
    let hb = blank(header);
    for m in finditer(&deref_re, &part.clean, part.opening + 1, part.end) {
        let d = M::new(&deref_re, &part.clean, m);
        let base = d.nn("base").to_vec();
        let offset = int(d.nn("off"))?;
        let b = txt(&base);
        if !pairs.contains(&(base.clone(), offset))
            || re(&format!(r"\bextern\s+M2C_UNK\s+{b}\s*;")).search(&part.clean[..part.opening], 0).is_none()
        {
            continue;
        }
        if re(&format!(r"\b{b}\b")).search(&hb, 0).is_some() {
            continue;
        }
        let Some(index_close) = close_paren(&part.clean, d.end() - 1) else { continue };
        if part.clean.get(index_close) != Some(&')') {
            continue;
        }
        let between = &part.clean[d.end()..index_close];
        let after = &part.clean[(index_close + 1).min(part.clean.len())..];
        if re(r" \* (?:4|0x4)\)$").search(between, 0).is_none()
            || re(r"\s*(?:=(?!=)|[-+*/%&|^]=|\+\+|--)").match_at(after, 0).is_some()
        {
            continue;
        }
        hits.push((d.start(), d.end(), cs(&format!("*(s32 *)((char *)&{b} + {} + (", txt(d.nn("off"))))));
    }
    Ok(if hits.len() == 1 { Some(edit(&part.source, &hits)) } else { None })
}

/// `byte_offsets_apply(asm)`.
pub fn byte_offsets_apply(asm: &[char]) -> R<bool> {
    let (lines, pairs) = offset_pairs(asm)?;
    Ok(!pairs.is_empty() || !indexed_word_pairs(&lines)?.is_empty())
}

const SECOND_ARG: &str = r"addiu \$sp, \$sp, -(?P<frame>@N)
sw \$ra, (?P<slot>@N)\(\$sp\)
lui \$a1, [^\n]+
jal (?P<callee>@I)
addiu \$a1, \$a1, [^\n]+
lw \$ra, (?P=slot)\(\$sp\)
(?:addu \$v0, \$zero, \$zero|move \$v0, \$zero)
jr \$ra
addiu \$sp, \$sp, (?P=frame)";

fn wrapper_offset(source: &[char], part: &View, name: &[char], header: &[char], callee: &[char], hit: &M, replacement: &[char]) -> R<Option<Text>> {
    let c = txt(callee);
    let context = blank(header);
    if rp(&format!(r"\b{c}\b|(?m:^[ \t]*#\s*define\s+arg0\b)")).search(&context, 0).is_some() || re(r"\barg0\b").search(&part.clean, 0).is_some() {
        return Ok(None);
    }
    let sig = rp(&format!(r"\bs32\s+{}\s*\(\s*(?P<params>void)\s*\)\s*$", esc(name)));
    let head = &part.clean[..part.opening];
    let signature = sig.search(head, 0).map(|m| M::new(&sig, head, m));
    let close_at = (part.opening..part.end).rev().find(|&i| part.clean[i] == '}').ok_or(())?;
    let body = &part.clean[part.opening + 1..close_at];
    let stmt = full(&format!(r"\s*{c}\(\s*{}\s*\);\s*return 0;\s*", esc(&part.clean[hit.start()..hit.end()])));
    let statements = fm(&stmt, body);
    let proto = re_m(&format!(r"^[ \t]*M2C_UNK {c}\((?P<arg>void \*)\);[ \t]*/\* extern \*/[ \t]*$"));
    let pre = &source[..part.opening];
    let prototype = finditer(&proto, pre, 0, pre.len());
    let n_calls = finditer(&re(&format!(r"\b{c}\s*\(")), &part.clean, 0, part.clean.len()).len();
    let (Some(signature), Some(_)) = (signature, statements) else { return Ok(None) };
    if prototype.len() != 1 || n_calls != 2 {
        return Ok(None);
    }
    let at = prototype[0][proto.names["arg"] * 2].unwrap();
    let (p0, p1) = signature.span_n("params");
    let mut with: Text = cs("arg0, ");
    with.extend_from_slice(replacement);
    Ok(Some(edit(source, &[(at, at, cs("s32, ")), (p0, p1, cs("s32 arg0")), (hit.start(), hit.end(), with)])))
}

/// `rewrite_byte_offsets(source, name, asm, header='')`.
pub fn rewrite_byte_offsets(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    if !contains(source, "M2C_UNK") || !contains(source, "&") {
        return Ok(None);
    }
    let (lines, pairs) = offset_pairs(asm)?;
    if lines.is_empty() {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(None);
    }
    let indexed = indexed_word_pairs(&lines)?;
    if !indexed.is_empty() {
        if let Some(c) = indexed_word_offset(&part, header, &indexed)?.filter(|t| !t.is_empty()) {
            return Ok(Some(c));
        }
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let joined: Text = {
        let mut o = vec![];
        for (i, l) in lines.iter().enumerate() {
            if i > 0 {
                o.push('\n');
            }
            o.extend_from_slice(l);
        }
        o
    };
    let second = full(SECOND_ARG);
    let wrapper = if lines.len() == 9 { fm(&second, &joined) } else { None };
    let byte_addr = rp(r"(?&)\s*(?P<base>@I)\s*\+\s*(?P<off>@N)\b(?!\s*[*%/])");
    let hb = blank(header);
    for m in finditer(&byte_addr, &part.clean, part.opening + 1, part.end) {
        let hit = M::new(&byte_addr, &part.clean, m);
        let base = hit.nn("base");
        let off = int(hit.nn("off"))?;
        let regs: Vec<&Text> = pairs.iter().filter(|(_, s, o)| s == base && *o == off).map(|(r, _, _)| r).collect();
        let b = txt(base);
        if regs.is_empty()
            || re(&format!(r"\bextern\s+M2C_UNK\s+{b}\s*;")).search(&part.clean[..part.opening], 0).is_none()
            || re(&format!(r"\b{b}\b")).search(&hb, 0).is_some()
            || re(r"/[*/]").search(&source[hit.start()..hit.end()], 0).is_some()
        {
            continue;
        }
        let before = &part.clean[..hit.start()];
        let mut e = before.len();
        while e > 0 && py_isspace(before[e - 1]) {
            e -= 1;
        }
        let name_at = (0..cut(&part.clean, part.opening).len()).rev().find(|&i| part.clean[i..].starts_with(name) && i + name.len() <= part.opening);
        let Some(name_at) = name_at else { return Err(()) };
        if before[..e].last() == Some(&')')
            || rp(&format!(r"\b@I[\s*]+{b}\s*(?=[=;,)\[])")).search(&part.clean[name_at..part.end], 0).is_some()
        {
            continue;
        }
        let replacement = cs(&format!("(char *)&{b} + {}", txt(hit.nn("off"))));
        let all_a1 = {
            let mut uniq: Vec<&Text> = regs.clone();
            uniq.dedup();
            uniq.len() == 1 && *uniq[0] == cs("$a1")
        };
        if let Some(w) = &wrapper {
            if all_a1 {
                return wrapper_offset(source, &part, name, header, w.nn("callee"), &hit, &replacement);
            }
        }
        edits.push((hit.start(), hit.end(), replacement));
    }
    Ok(if !edits.is_empty() && edits.len() <= 4 { Some(edit(source, &edits)) } else { None })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |r: R<Option<Text>>| match r {
        Ok(v) => opt(v, |t| s(&t)),
        Err(()) => "ni".into(),
    };
    let _ = (strip, find);
    match name {
        "measured_address_repairs.byte_offsets_apply" => Some(byte_offsets_apply(&text(a[0])).map_or("ni".into(), b)),
        "measured_address_repairs.rewrite_byte_offsets" => {
            Some(opt_text(rewrite_byte_offsets(&text(a[0]), &text(a[1]), &text(a[2]), &a.get(3).map(|x| text(x)).unwrap_or_default())))
        }
        "measured_address_repairs.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|p| {
                    let it = items(p);
                    (text(it[0]), text(it[1]), text(it[2]))
                })
                .collect();
            let table = if a[4] == "none" {
                None
            } else {
                let syms: Vec<super::symbols::Symbol> = items(a[4])
                    .iter()
                    .map(|p| {
                        let it = items(p);
                        super::symbols::Symbol { name: s_of(it[0]), address: int(it[1]) as i128, size: int(it[2]) as i128, kind: s_of(it[3]) }
                    })
                    .collect();
                Some(SymbolTable::new(&syms))
            };
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref())?;
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

fn s_of(a: &str) -> String {
    super::fmt::text(a).iter().collect()
}
