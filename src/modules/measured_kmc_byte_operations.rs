//! measured_kmc_byte_operations.py: byte-width operations corroborated by a linked KMC instruction diff.
//! `rows` are `(mark, left, right)` text triples; `resolve` (a Python callable) is passed as symbol/value pairs, empty meaning `None`.
//! `ni`: `normalized_integer_lines` hands over (a non-ASCII hex digit), or a literal beyond `i128`.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = (Text, Text, Text);

fn g(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { g(&escape(t)) }
fn int_(t: &[char]) -> Result<i128, ()> { integer(t).ok_or(()) }
/// `int(text)` of `\d+` text; a value beyond u128 saturates (every comparison it enters is then false either way).
fn dec(t: &[char]) -> u128 { g(t).parse::<u128>().unwrap_or(u128::MAX) }

fn table_re() -> Regex { re(&format!(r"lui (\$\w+), %hi\(({IDENT})\)\naddu \1, \1, (\$\w+)\n(?:(?:jal|jr) [^\n]+\n)?lbu \$\w+, %lo\(\2\)\(\1\)")) }
fn test_pat() -> String {
    format!(r"lui \$v1, %hi\(({IDENT})\)\nlbu \$v1, %lo\(\1\)\(\$v1\)\naddiu \$v0, \$zero, (\d+)\nbne \$v1, \$v0, 44\naddiu \$a1, \$zero, 1\nlui \$v0, %hi\(({IDENT})\)\nlh \$v0, %lo\(\3\)\(\$v0\)\nsltu \$v0, \$zero, \$v0\nandi \$v1, \$a0, 255\nslt \$v0, \$v0, \$v1\nxori \$a1, \$v0, 1\njr \$ra\nandi \$v0, \$a1, 255")
}
fn flags_re() -> Regex {
    re(&format!(r"lui \$v1, %hi\(({IDENT})\)\nlw \$v1, %lo\(\1\)\(\$v1\)\nlbu \$(a[12]), (\d+)\(\$v1\)\nmove \$s0, \$v0\nmove \$a0, \$s0\n(andi|ori) \$\2, \$\2, (\d+)\n(?:move \$a1, \$a2\n)?jal ({IDENT})\nsb \$\2, \3\(\$v1\)"))
}
fn clamp_target_pat() -> String {
    format!(r"addiu \$sp, \$sp, -24\nandi \$v0, \$a0, 65535\nsltiu \$v0, \$v0, (\d+)\nbnez \$v0, 24\nsw \$ra, 16\(\$sp\)\naddiu \$a0, \$zero, (\d+)\nandi \$v0, \$a1, 65535\nsltiu \$v0, \$v0, (\d+)\nbeql \$v0, \$zero, 40\naddiu \$a1, \$zero, (\d+)\nandi \$v0, \$a1, 65535\nsll \$v1, \$v0, (\d+)\naddu \$v1, \$v1, \$v0\nsll \$v1, \$v1, (\d+)\naddu \$a0, \$a0, \$v1\nandi \$v0, \$a0, 65535\nlui \$a0, %hi\(({IDENT})\)\naddu \$a0, \$a0, \$v0\njal ({IDENT})\nlbu \$a0, %lo\(\7\)\(\$a0\)\nlw \$ra, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24")
}
fn extern_pat(sym: &str) -> Regex { re_m(&format!(r"(?m)^\s*extern\s+(?:M2C_UNK|s32|u32)\s+{sym}\s*;")) }

fn lines_of(rows: &[Row], side: usize) -> Option<Vec<Text>> {
    let v: Vec<Text> = rows.iter().map(|r| if side == 1 { r.1.clone() } else { r.2.clone() }).filter(|t| !t.is_empty()).collect();
    normalized_integer_lines(&v)
}
fn join_nl(v: &[Text]) -> Text { v.iter().enumerate().flat_map(|(i, l)| { let mut x = if i > 0 { vec!['\n'] } else { vec![] }; x.extend(l); x }).collect() }

fn aligned(rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let all = |side: usize| -> Option<Vec<Text>> {
        let v: Vec<Text> = rows.iter().map(|r| if side == 1 { r.1.clone() } else { r.2.clone() }).collect();
        normalized_integer_lines(&v)
    };
    let (a, b) = (all(1)?, all(2)?);
    Some(a.into_iter().zip(b).collect())
}

fn word_scale(rows: &[Row], target: &Caps, tt: &[char], cand: &Caps, ct: &[char], resolve: &[(Text, Option<i128>)]) -> Option<bool> {
    let look = |s: &[char]| resolve.iter().find(|(k, _)| k == s).and_then(|(_, v)| *v);
    let (start, wrong) = (look(group(tt, target, 2)), look(group(ct, cand, 2)));
    let (Some(start), Some(wrong)) = (start, wrong) else { return Some(false) };
    if wrong != start + 3 { return Some(false); }
    let shift = cs(&format!(r"sll {}, \$\w+, 2", esc(group(ct, cand, 3))));
    let right: Vec<Text> = rows.iter().map(|r| r.2.clone()).collect();
    let norm = normalized_integer_lines(&right)?;
    Some(rows.iter().zip(norm).any(|(r, op)| r.1.is_empty() && fullmatch(&[&shift], 0, &op).is_some()))
}

fn scaled_buffer(part: &View, header: &[char], rows: &[Row], after: usize, index: &[char]) -> Result<Option<(usize, usize)>, ()> {
    if fullmatch(&[&cs(IDENT)], 0, index).is_none() { return Ok(None); }
    let al = aligned(rows).ok_or(())?;
    let sll = cs(r"sll \$a1, \$a1, (\d+)");
    let ok = al.iter().any(|(a, b)| match fullmatch(&[&sll], 0, a) {
        Some(m) => { let n = dec(group(a, &m, 1)); n != u128::MAX && g(b) == format!("sll $a1, $a1, {}", n + 2) }
        None => false,
    });
    if !ok { return Ok(None); }
    let tail = slice(&part.clean, after, part.end);
    let ix = g(index);
    let Some(e) = re(&format!(r"\s*,\s*\({ix}\s*\*\s*({NUMBER})\)\s*\+\s*&({IDENT})\s*,\s*({NUMBER})\s*\)")).match_at(tail, 0) else { return Ok(None) };
    let (stride, base, length) = (group(tail, &e, 1), group(tail, &e, 2), group(tail, &e, 3));
    if int_(stride)? != int_(length)? { return Ok(None); }
    let bs = g(base);
    let mut hay = blank(header);
    hay.extend(slice(&part.clean, part.end, usize::MAX));
    let word = re(&format!(r"\b{bs}\b"));
    if word.search(&hay, 0).is_some() || finditer(&word, &part.clean, 0, part.clean.len()).len() != 2 { return Ok(None); }
    let lui = format!("lui $v0, %hi({bs})");
    let add = format!("addiu $a2, $zero, {}", int_(length)?);
    if !al.iter().any(|(a, b)| g(a) == lui && g(b) == lui) || !al.iter().any(|(a, b)| g(a) == add && g(b) == add) { return Ok(None); }
    let pre = slice(&part.clean, 0, part.opening);
    let m = re_m(&format!(r"(?m)^\s*extern\s+(M2C_UNK|s32|u32)\s+{bs}\s*;")).search(pre, 0);
    Ok(m.map(|m| (m[2].unwrap(), m[3].unwrap())))
}

fn shared_buffer_casts(part: &View, rows: &[Row], before: usize, after: usize, index: &[char], table: &[char]) -> Result<Vec<Edit>, ()> {
    if fullmatch(&[&cs(IDENT)], 0, index).is_none() { return Ok(vec![]); }
    let al = aligned(rows).ok_or(())?;
    let trace: Vec<Text> = al.iter().filter(|(l, _)| !l.is_empty()).map(|(l, _)| l.clone()).collect();
    let trace = join_nl(&trace);
    let pat = re(&format!(r"sll \$s1, \$s2, (\d+)\naddu \$s1, \$s1, \$s2\nsll \$s1, \$s1, (\d+)\nlui \$s0, %hi\(({IDENT})\)\naddiu \$s0, \$s0, %lo\(\3\)\nmove \$a0, \$s2\njal ({IDENT})\naddu \$a1, \$s1, \$s0\naddiu \$s0, \$s0, -(\d+)\nlui \$a0, %hi\(({IDENT})\)\naddu \$a0, \$a0, \$s2\nlbu \$a0, %lo\(\6\)\(\$a0\)\naddu \$a1, \$s1, \$s0\njal ({IDENT})\naddiu \$a2, \$zero, (\d+)"));
    let Some(t) = pat.search(&trace, 0) else { return Ok(vec![]) };
    if group(&trace, &t, 6) != table { return Ok(vec![]); }
    let (lead_s, shift_s, base, prepare, delta_s, consume, width_s) = (group(&trace, &t, 1), group(&trace, &t, 2), group(&trace, &t, 3),
        group(&trace, &t, 4), group(&trace, &t, 5), group(&trace, &t, 7), group(&trace, &t, 8));
    let (lead, shift, delta, width) = (dec(lead_s), dec(shift_s), dec(delta_s), dec(width_s));
    if !(0 < lead && lead < 8 && 0 < shift && shift < 8 && 0 < delta && delta <= 8191 && base != table
        && width == ((1u128 << lead) + 1) << shift) { return Ok(vec![]); }
    let prior_shift = format!(r"sll (\$s[0-7]), \1, {}", shift + 2);
    let prior_delta = format!(r"addiu (\$s[0-7]), \1, -{}", delta * 4);
    let (ls, ld) = (format!("sll $s1, $s1, {shift}"), format!("addiu $s0, $s0, -{delta}"));
    if !al.iter().any(|(l, r)| g(l) == ls && fullmatch(&[&cs(&prior_shift)], 0, r).is_some()) { return Ok(vec![]); }
    if !al.iter().any(|(l, r)| g(l) == ld && fullmatch(&[&cs(&prior_delta)], 0, r).is_some()) { return Ok(vec![]); }
    let pre = slice(&part.clean, 0, part.opening);
    if extern_pat(&g(base)).search(pre, 0).is_none() { return Ok(vec![]); }
    let (ix, bs, pr, co) = (g(index), g(base), g(prepare), g(consume));
    let region = slice(&part.clean, part.opening + 1, before);
    let Some(ls_) = re(&format!(r"\b({IDENT})\s*=\s*{ix}\s*\*\s*({NUMBER});\s*{pr}\({ix},\s*\1\s*\+\s*((?&){bs})\);\s*{co}\(\s*$")).search(region, 0) else { return Ok(vec![]) };
    if int_(group(region, &ls_, 2))? != width as i128 { return Ok(vec![]); }
    let stride = g(group(region, &ls_, 1));
    let tail = slice(&part.clean, after, part.end);
    let Some(ts) = re(&format!(r",\s*{stride}\s*\+\s*\(((?&){bs})\s*-\s*({NUMBER})\),\s*({NUMBER})\);")).match_at(tail, 0) else { return Ok(vec![]) };
    if int_(group(tail, &ts, 2))? != delta as i128 || int_(group(tail, &ts, 3))? != width as i128 { return Ok(vec![]); }
    let (a, b) = (part.opening + 1 + ls_[6].unwrap(), after + ts[2].unwrap());
    Ok(vec![(a, a, cs("(u8 *)")), (b, b, cs("(u8 *)"))])
}

fn table_index(part: &View, header: &[char], rows: &[Row], tt: &[char], target: &Caps) -> Result<Option<Text>, ()> {
    let symbol = group(tt, target, 2).to_vec();
    let ss = g(&symbol);
    let body = part.body();
    let access = finditer(&re(&format!(r"\*\(\s*&{ss}\s*\+\s*")), body, 0, body.len());
    if access.len() != 1 || extern_pat(&ss).search(slice(&part.clean, 0, part.opening), 0).is_none() { return Ok(None); }
    let start = part.opening + 1 + access[0][0].unwrap();
    let edge = part.opening + 1 + access[0][1].unwrap();
    let Some(end) = close_paren(&part.clean, start + 1) else { return Ok(None) };
    if end == 0 || !(edge < end && end <= part.end) || slice(&part.clean, edge, end - 1).iter().any(|c| ";{}".contains(*c)) { return Ok(None); }
    let index = slice(&part.source, edge, end - 1).to_vec();
    let mut changes: Vec<Edit> = vec![(start, end, cs(&format!("((u8 *)&{ss})[{}]", g(&index))))];
    if let Some(sp) = scaled_buffer(part, header, rows, end, &index)? {
        changes.push((sp.0, sp.1, cs("u8")));
    } else {
        changes.extend(shared_buffer_casts(part, rows, start, end, &index, &symbol)?);
    }
    Ok(Some(edit(&part.source, &changes)))
}

fn word_flags(part: &View, ft: &[char], target: &Caps) -> Result<Option<Text>, ()> {
    let body = part.body();
    let pat = re(&format!(r"\b({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ({NUMBER})\) ([&|]) ({NUMBER});\s+M2C_FIELD\(\2, u8 \*, \3\) = \1;\s+({IDENT})\({IDENT}, \1\);"));
    let Some(hit) = pat.search(body, 0) else { return Ok(None) };
    if group(body, &hit, 6) != group(ft, target, 6) || group(body, &hit, 2) != group(ft, target, 1) { return Ok(None); }
    if int_(group(body, &hit, 3))? != dec(group(ft, target, 3)) as i128 { return Ok(None); }
    let mask = int_(group(body, &hit, 5))?;
    let (op_t, op_h) = (g(group(ft, target, 4)) == "andi", group(body, &hit, 4) == ['&']);
    if mask != dec(group(ft, target, 5)) as i128 || op_t != op_h || mask > 255 { return Ok(None); }
    let value = g(group(body, &hit, 1));
    if finditer(&re(&format!(r"\b{value}\b")), body, 0, body.len()).len() != 4 { return Ok(None); }
    let Some(d) = re(&format!(r"\bu8(?=\s+{value}\s*;)")).search(slice(body, 0, hit[0].unwrap()), 0) else { return Ok(None) };
    let start = part.opening + 1;
    Ok(Some(edit(&part.source, &[(start + d[0].unwrap(), start + d[1].unwrap(), cs("s32"))])))
}

fn status_test(part: &View, name: &[char], header: &[char], st: &[char], target: &Caps) -> Result<Option<Text>, ()> {
    let helper = "__repair_halfword_nonzero";
    let pre = slice(&part.clean, 0, part.opening);
    let sig = re(&format!(r"\bs32\s+{}\(s32 ({IDENT})\)\s*$", esc(name))).search(pre, 0);
    let body = part.body();
    let src = fullmatch(&[&cs(&format!(r"\s*s32 ({IDENT});\s*\1 = 1;\s*if \(({IDENT}) == ({NUMBER})\) \{{\s*\1 = (\({IDENT}\)) >= \(({IDENT}) & 0xFF\);\s*\}}\s*return \1 & 0xFF;\s*"))], 0, body);
    let (Some(src), Some(sig)) = (src, sig) else { return Ok(None) };
    let hc = cs(helper);
    let has = |t: &[char]| t.windows(hc.len()).any(|w| w == &hc[..]);
    if group(body, &src, 5) != group(pre, &sig, 1) || has(&part.source) || has(header) { return Ok(None); }
    let status = g(group(st, target, 3));
    if g(group(body, &src, 4)) != format!("({status})") || group(body, &src, 2) != group(st, target, 1) { return Ok(None); }
    if int_(group(body, &src, 3))? != dec(group(st, target, 2)) as i128 { return Ok(None); }
    if re(&format!(r"\bextern\s+s16\s+{status}\s*;")).search(pre, 0).is_none() { return Ok(None); }
    let start = part.opening + 1;
    Ok(Some(edit(&part.source, &[
        (sig[0].unwrap(), sig[0].unwrap(), cs(&format!("static inline s32 {helper}(s16 value) {{ return value != 0; }}\n"))),
        (start + src[8].unwrap(), start + src[9].unwrap(), cs(&format!("({helper}({status}))"))),
    ])))
}

fn clamped_index(part: &View, name: &[char], ct: &[char], target: &Caps) -> Result<Option<Text>, ()> {
    let body = part.body();
    let pat = format!(r"\s*s32 ({IDENT});\s*s32 ({IDENT});\s*\1 = ({IDENT});\s*\2 = ({IDENT});\s*if \(\(u32\) \(\1 & 0xFFFF\) >= ({NUMBER})\) \{{\s*\1 = ({NUMBER});\s*\}}\s*if \(\(u32\) \(\2 & 0xFFFF\) >= ({NUMBER})\) \{{\s*\2 = ({NUMBER});\s*\}}\s*({IDENT})\(\*\(&({IDENT}) \+ \(\(\1 \+ \(\(\2 & 0xFFFF\) \* ({NUMBER})\)\) & 0xFFFF\)\), \2\);\s*");
    let src = fullmatch(&[&cs(&pat)], 0, body);
    let pre = slice(&part.clean, 0, part.opening);
    let sig = re(&format!(r"\bvoid\s+{}\(s32 ({IDENT}), s32 ({IDENT})\)\s*$", esc(name))).search(pre, 0);
    let (Some(s), Some(sig)) = (src, sig) else { return Ok(None) };
    let sg = |k: usize| group(body, &s, k);
    if group(pre, &sig, 1) != sg(3) || group(pre, &sig, 2) != sg(4) || sg(9) != group(ct, target, 8) || sg(9) == name || sg(10) != group(ct, target, 7) { return Ok(None); }
    let mut six: Vec<&[char]> = vec![sg(3), sg(4), sg(1), sg(2), sg(10), sg(9)];
    six.sort();
    six.dedup();
    if six.len() != 6 { return Ok(None); }
    let (width, height, x, y, stride) = (int_(sg(5))?, int_(sg(7))?, int_(sg(6))?, int_(sg(8))?, int_(sg(11))?);
    let (lead, tail) = (dec(group(ct, target, 5)), dec(group(ct, target, 6)));
    let t = |k: usize| dec(group(ct, target, k)) as i128;
    if !(0 < lead && lead < 16 && 0 < tail && tail < 16) { return Ok(None); }
    if stride != (((1i128 << lead) + 1) << tail) { return Ok(None); }
    if (width, height, x, y) != (t(1), t(3), t(2), t(4)) { return Ok(None); }
    if !(0 <= x && x < width && width <= 65535) || !(0 <= y && y < height && height <= 65535) || (height - 1) * stride >= (1i128 << 31) - 65535 { return Ok(None); }
    let (col, arg, row, call, table) = (g(sg(1)), g(sg(3)), g(sg(4)), g(sg(9)), g(sg(10)));
    let fixed = format!("\n    u16 {col} = {arg};\n\n    if ({col} >= {width}) {{\n        {col} = {x};\n    }}\n    if ((u16){row} >= {height}) {{\n        {row} = {y};\n    }}\n    {col} += (u16){row} * {stride};\n    {call}(((u8 *)&{table})[{col}], {row});\n");
    Ok(Some(edit(&part.source, &[(part.opening + 1, part.end - 1, cs(&fixed))])))
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: &[(Text, Option<i128>)]) -> Result<Vec<(Text, Text)>, ()> {
    if !(12..=30).contains(&rows.len()) || !rows.iter().any(|r| r.0 != [' ']) { return Ok(vec![]); }
    let target = join_nl(&lines_of(rows, 1).ok_or(())?);
    let candidate = join_nl(&lines_of(rows, 2).ok_or(())?);
    let tre = table_re();
    let (table, old_table) = (tre.search(&target, 0), tre.search(&candidate, 0));
    let fre = flags_re();
    let (flags, old_flags) = (fre.search(&target, 0), fre.search(&candidate, 0));
    enum B { Table, Flags, Status }
    let mut clamp: Option<Caps> = None;
    let (family, build, witness): (&str, B, Caps);
    let status_hit = fullmatch(&[&cs(&test_pat())], 0, &target);
    if let (Some(t), Some(o), false) = (&table, &old_table, resolve.is_empty()) {
        if word_scale(rows, t, &target, o, &candidate, resolve).ok_or(())? {
            clamp = fullmatch(&[&cs(&clamp_target_pat())], 0, &target);
            family = "measured_byte_table_index"; build = B::Table; witness = t.clone();
        } else if let (Some(f), Some(of)) = (&flags, &old_flags) {
            if flag_registers(f, &target, of, &candidate) { family = "measured_word_flag_argument"; build = B::Flags; witness = f.clone(); }
            else if let Some(s) = status_branch(&status_hit, rows) { family = "measured_halfword_status_test"; build = B::Status; witness = s; }
            else { return Ok(vec![]); }
        } else if let Some(s) = status_branch(&status_hit, rows) { family = "measured_halfword_status_test"; build = B::Status; witness = s; }
        else { return Ok(vec![]); }
    } else if let (Some(f), Some(of)) = (&flags, &old_flags) {
        if flag_registers(f, &target, of, &candidate) { family = "measured_word_flag_argument"; build = B::Flags; witness = f.clone(); }
        else if let Some(s) = status_branch(&status_hit, rows) { family = "measured_halfword_status_test"; build = B::Status; witness = s; }
        else { return Ok(vec![]); }
    } else if let Some(s) = status_branch(&status_hit, rows) { family = "measured_halfword_status_test"; build = B::Status; witness = s; }
    else { return Ok(vec![]); }
    let Some(mut part) = view(source, name) else { return Ok(vec![]) };
    let end = close(&part.clean, part.opening, '{', '}');
    let Some(end) = end.filter(|&e| e != 0) else { return Ok(vec![]) };
    part.end = end;
    if let Some(c) = &clamp {
        if let Some(f) = clamped_index(&part, name, &target, c)? {
            if !f.is_empty() { return Ok(vec![(cs("measured_clamped_byte_index"), f)]); }
        }
    }
    let fixed = match build {
        B::Table => table_index(&part, header, rows, &target, &witness)?,
        B::Flags => word_flags(&part, &target, &witness)?,
        B::Status => status_test(&part, name, header, &target, &witness)?,
    };
    Ok(match fixed { Some(f) if !f.is_empty() => vec![(cs(family), f)], _ => vec![] })
}

fn flag_registers(t: &Caps, tt: &[char], c: &Caps, ct: &[char]) -> bool {
    g(group(tt, t, 2)) == "a1" && g(group(ct, c, 2)) == "a2"
        && [3usize, 4, 5, 6, 1].iter().all(|&k| group(tt, t, k) == group(ct, c, k))
        && { let needle = cs(&format!("move $a1, $a2\njal {}", g(group(ct, c, 6)))); ct.windows(needle.len()).any(|w| w == &needle[..]) }
}

fn status_branch(hit: &Option<Caps>, rows: &[Row]) -> Option<Caps> {
    let h = hit.as_ref()?;
    let want = "sltu $v0, $zero, $v0";
    let any = rows.iter().any(|(_, l, r)| g(l).split_whitespace().collect::<Vec<_>>().join(" ") == want && r.is_empty());
    if any { Some(h.clone()) } else { None }
}

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: &[(Text, Option<i128>)]) -> Option<Vec<(Text, Text)>> {
    run(source, name, header, rows, resolve).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_operations.variants" => {
            let rows: Vec<Row> = items(a[3]).into_iter().map(|r| { let it = items(r); (text(it[0]), text(it[1]), text(it[2])) }).collect();
            let resolve: Vec<(Text, Option<i128>)> = if a.len() > 4 && a[4] != "none" {
                items(a[4]).into_iter().map(|p| { let it = items(p); (text(it[0]), if it[1] == "none" { None } else { Some(int(it[1]) as i128) }) }).collect()
            } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &resolve) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
