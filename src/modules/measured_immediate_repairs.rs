//! measured_immediate_repairs.py: change a source literal when a near-exact MIPS diff identifies its operand.
//! Complete; `None` (`ni`) where an integer passes 128 bits (Python's are unbounded).
use super::integer_repair_support::{calls, edit, integer, split_args, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{lstrip, strip};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Fail = ();

const REG: &str = r"\$\w+";
const NUMBER: &str = r"(?:0x[\da-fA-F]+|\d+)";
const LITERAL: &str = r"(?<![\w.])(?<![eE][-+])(0[xX][0-9a-fA-F]+|\d+)([uUlL]*)(?![\w.])";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn full(pattern: &str) -> Regex {
    re(&format!(r"(?:{pattern})\Z"))
}

fn int(t: &[char]) -> Result<i128, Fail> {
    integer(t).ok_or(())
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}

/// `literal_change(hit, start, old, new)` with `hit = LITERAL.fullmatch(text)` already taken from `text`.
fn literal_change(text: &[char], start: usize, old: i128, new: i128) -> Result<Option<Edit>, Fail> {
    let Some(hit) = full(LITERAL).match_at(text, 0) else { return Ok(None) };
    if int(g(text, &hit, 1))? != old {
        return Ok(None);
    }
    let digits = g(text, &hit, 1);
    let hex = digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X');
    let mut value = if hex {
        if new < 0 { format!("-0x{:X}", -new) } else { format!("0x{new:X}") }
    } else {
        new.to_string()
    };
    value.push_str(&st(g(text, &hit, 2)));
    Ok(Some((start + hit[0].unwrap(), start + hit[1].unwrap(), cs(&value))))
}

fn direct_call(rows: &[Row], index: usize, register: &[char]) -> Option<Text> {
    let jal = full(&format!(r"jal\s+({IDENT})"));
    if index > 0 {
        let (marker, target, candidate) = &rows[index - 1];
        if *marker == cs(" ") && target == candidate {
            if let Some(j) = jal.match_at(target, 0) {
                return Some(g(target, &j, 1).to_vec());
            }
        }
    }
    let after = format!(r"\S+\s+{}(?:,|$)", st(&escape(register)));
    let after = re(&after);
    let bj = re(r"^[bj]");
    for (marker, target, candidate) in rows.iter().skip(index + 1).take(4) {
        if *marker == cs(" ") && target == candidate {
            if let Some(j) = jal.match_at(target, 0) {
                return Some(g(target, &j, 1).to_vec());
            }
        }
        for text in [target, candidate] {
            if text.is_empty() || bj.match_at(text, 0).is_some() || after.match_at(text, 0).is_some() {
                return None;
            }
        }
    }
    None
}

fn imm() -> Regex {
    full(&format!(r"(addiu|ori|andi)\s+({REG}),\s*({REG}),\s*({NUMBER})"))
}

fn same3(a: &[char], x: &[Option<usize>], b: &[char], y: &[Option<usize>]) -> bool {
    (1..=3).all(|k| g(a, x, k) == g(b, y, k))
}

type Change = (usize, Text, Text);

fn call_arguments(part: &View, rows: &[Row], changes: &[Change]) -> Result<Vec<Edit>, Fail> {
    let imm = imm();
    let a_reg = full(r"\$a[0-3]");
    let mut bound: Vec<(Text, Vec<(usize, i128, i128)>)> = vec![];
    for (index, left, right) in changes {
        let (want, have) = (imm.match_at(left, 0), imm.match_at(right, 0));
        let (Some(want), Some(have)) = (want, have) else { return Ok(vec![]) };
        let w1 = g(left, &want, 1);
        if !same3(left, &want, right, &have)
            || !(w1 == cs("addiu").as_slice() || w1 == cs("ori").as_slice())
            || g(left, &want, 3) != cs("$zero").as_slice()
            || a_reg.match_at(g(left, &want, 2), 0).is_none()
        {
            return Ok(vec![]);
        }
        let reg = g(left, &want, 2);
        let Some(callee) = direct_call(rows, *index, reg) else { return Ok(vec![]) };
        let item = ((reg[reg.len() - 1] as u8 - b'0') as usize, int(g(right, &have, 4))?, int(g(left, &want, 4))?);
        match bound.iter_mut().find(|(c, _)| *c == callee) {
            Some(slot) => slot.1.push(item),
            None => bound.push((callee, vec![item])),
        }
    }
    if bound.len() != 1 {
        return Ok(vec![]);
    }
    let (callee, arguments) = &bound[0];
    let sites = calls(part, callee);
    let mut idx: Vec<usize> = arguments.iter().map(|a| a.0).collect();
    idx.sort();
    idx.dedup();
    if sites.len() != 1 || idx.len() != arguments.len() {
        return Ok(vec![]);
    }
    let (start, end) = sites[0];
    let args = split_args(slice(&part.clean, start, end));
    let mut edits = vec![];
    for &(index, old, new) in arguments {
        if index >= args.len() || !(0..=32767).contains(&new) {
            return Ok(vec![]);
        }
        let (a, b) = args[index];
        let arg = slice(&part.clean, start + a, start + b);
        let lead = arg.len() - lstrip(arg).len();
        match literal_change(strip(arg), start + a + lead, old, new)? {
            Some(p) => edits.push(p),
            None => return Ok(vec![]),
        }
    }
    Ok(edits)
}

fn branch_mask(part: &View, rows: &[Row], index: usize, left: &[char], right: &[char]) -> Result<Vec<Edit>, Fail> {
    let imm = imm();
    let (Some(want), Some(have)) = (imm.match_at(left, 0), imm.match_at(right, 0)) else { return Ok(vec![]) };
    if g(left, &want, 1) != cs("andi").as_slice() || !same3(left, &want, right, &have) || index + 1 >= rows.len() {
        return Ok(vec![]);
    }
    let (marker, target, candidate) = &rows[index + 1];
    let branch = re(&format!(r"b(?:eq|ne)z?l?\s+({REG}),\s*")).match_at(target, 0);
    let Some(branch) = branch else { return Ok(vec![]) };
    if *marker != cs(" ") || target != candidate || g(target, &branch, 1) != g(left, &want, 2) {
        return Ok(vec![]);
    }
    let mask = re(&format!(r"\(\s*{IDENT}\s*&\s*({LITERAL})\s*\)"));
    let mut edits = vec![];
    for m in finditer(&mask, &part.clean, part.opening + 1, part.end) {
        let (a, b) = (m[2].unwrap(), m[3].unwrap());
        if let Some(p) = literal_change(&part.clean[a..b], a, int(g(right, &have, 4))?, int(g(left, &want, 4))?)? {
            edits.push(p);
        }
    }
    Ok(if edits.len() == 1 { edits } else { vec![] })
}

fn width_types(op: &[char]) -> (&'static str, bool) {
    let w = match st(op).as_str() {
        "lb" | "lbu" | "sb" => r"s8|u8|char|signed\s+char|unsigned\s+char",
        "lh" | "lhu" | "sh" => r"s16|u16|short|unsigned\s+short",
        _ => r"s32|u32|int|unsigned\s+int",
    };
    (w, op.first() == Some(&'l'))
}

fn byte_offset(part: &View, left: &[char], right: &[char]) -> Result<Vec<Edit>, Fail> {
    let memory = full(&format!(r"(lb|lbu|lh|lhu|lw|sb|sh|sw)\s+({REG}),\s*(-?{NUMBER})?\(({REG})\)"));
    let (Some(want), Some(have)) = (memory.match_at(left, 0), memory.match_at(right, 0)) else { return Ok(vec![]) };
    let grp = |t: &[char], m: &[Option<usize>], k: usize| -> Text {
        if m[2 * k].is_some() { g(t, m, k).to_vec() } else { vec![] }
    };
    if (grp(left, &want, 1), grp(left, &want, 2), grp(left, &want, 4)) != (grp(right, &have, 1), grp(right, &have, 2), grp(right, &have, 4)) {
        return Ok(vec![]);
    }
    let base = grp(left, &want, 4);
    if ["$sp", "$fp", "$s8", "$gp"].iter().any(|b| cs(b) == base) {
        return Ok(vec![]);
    }
    if grp(left, &want, 3).first() == Some(&'-') || grp(right, &have, 3).first() == Some(&'-') {
        return Ok(vec![]);
    }
    let num = |t: &[char], m: &[Option<usize>]| -> Result<i128, Fail> {
        let x = grp(t, m, 3);
        int(if x.is_empty() { &['0'] } else { &x })
    };
    let (old, new) = (num(right, &have)?, num(left, &want)?);
    if !(0..=32767).contains(&old) || !(0..=32767).contains(&new) {
        return Ok(vec![]);
    }
    let (typ, reads) = width_types(&grp(left, &want, 1));
    let clean = &part.clean;
    let mut edits = vec![];
    let type_arg = full(&format!(r"\s*(?:{typ})\s*\*\s*"));
    let eq = re(r"\s*=(?!=)");
    for (start, end) in calls(part, &cs("M2C_FIELD")) {
        let args = split_args(slice(clean, start, end));
        if args.len() != 3 {
            continue;
        }
        let (x, y) = args[1];
        if type_arg.match_at(slice(clean, start + x, start + y), 0).is_none() {
            continue;
        }
        let store = eq.match_at(slice_from(clean, end + 1), 0).is_some();
        if reads == store {
            continue;
        }
        let (x, y) = args[2];
        let arg = slice(clean, start + x, start + y);
        let lead = arg.len() - lstrip(arg).len();
        if let Some(p) = literal_change(strip(arg), start + x + lead, old, new)? {
            edits.push(p);
        }
    }
    if reads {
        let ptr = re(&format!(
            r"\*\s*\(\s*(?:{typ})\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*{IDENT}\s*\+\s*({LITERAL})\s*\)(?!\s*=(?!=))"
        ));
        for m in finditer(&ptr, clean, part.opening + 1, part.end) {
            let (a, b) = (m[2].unwrap(), m[3].unwrap());
            if let Some(p) = literal_change(&clean[a..b], a, old, new)? {
                edits.push(p);
            }
        }
    }
    Ok(if edits.len() == 1 { edits } else { vec![] })
}

fn unsigned_byte_store(part: &View, rows: &[Row], changes: &[Change]) -> Result<Option<Text>, Fail> {
    let immediates: Vec<&Change> = changes.iter().filter(|c| rows[c.0].0 == cs("i")).collect();
    if immediates.len() != 1 || changes.iter().any(|c| rows[c.0].0 != cs("i") && rows[c.0].0 != cs("r")) {
        return Ok(None);
    }
    let (index, left, right) = (immediates[0].0, &immediates[0].1, &immediates[0].2);
    let want = full(&format!(r"addiu ({REG}), \$zero, ({NUMBER})")).match_at(left, 0);
    let have = full(&format!(r"addiu ({REG}), \$zero, -({NUMBER})")).match_at(right, 0);
    let (Some(want), Some(have)) = (want, have) else { return Ok(None) };
    let reg = g(left, &want, 1);
    if reg != g(right, &have, 1) {
        return Ok(None);
    }
    let value = int(g(left, &want, 2))?;
    if !(128..=255).contains(&value) || int(g(right, &have, 2))? != 256 - value {
        return Ok(None);
    }
    let tail: Vec<&Row> = rows.iter().skip(index + 1).take(3).collect();
    if tail.len() < 2 {
        return Ok(None);
    }
    let Some(high) = full(&format!(r"lui ({REG}), %hi\(({IDENT})\)")).match_at(&tail[0].1, 0) else { return Ok(None) };
    if g(&tail[0].1, &high, 1) == reg {
        return Ok(None);
    }
    let (base, symbol) = (g(&tail[0].1, &high, 1), g(&tail[0].1, &high, 2));
    let expected = cs(&format!("sb {}, %lo({})({})", st(reg), st(symbol), st(base)));
    let store = if tail[1].1 == cs("jr $ra") { 2 } else { 1 };
    if tail.len() <= store || tail[store].1 != expected || tail[..store + 1].iter().any(|(k, a, b)| *k != cs(" ") || a != b) {
        return Ok(None);
    }
    let sym = st(symbol);
    let head = slice(&part.clean, 0, part.opening);
    if re_m(&format!(r"^\s*extern\s+(?:s8|signed\s+char)\s+{sym}\s*;")).search(head, 0).is_none() {
        return Ok(None);
    }
    let assignment = re_m(&format!(r"^[ \t]*({sym})\s*=\s*({NUMBER})\s*;"));
    let sites = finditer(&assignment, &part.clean, part.opening + 1, part.end);
    if sites.len() != 1 || int(g(&part.clean, &sites[0], 2))? != value || re(&format!(r"\b{sym}\b")).find_all(part.body()).len() != 1 {
        return Ok(None);
    }
    let (a, b) = (sites[0][2].unwrap(), sites[0][3].unwrap());
    Ok(Some(edit(&part.source, &[(a, b, cs(&format!("*(unsigned char *)&{sym}")))])))
}

const MAX_SITES: usize = 8;

/// The access width in bytes, whether it is a float, and whether it reads.
fn access(op: &str) -> (usize, bool, bool) {
    let width = match op {
        "lb" | "lbu" | "sb" => 1,
        "lh" | "lhu" | "sh" => 2,
        "ldc1" | "sdc1" => 8,
        _ => 4,
    };
    (width, op.ends_with("c1"), op.starts_with('l'))
}

fn type_names(width: usize, float: bool) -> &'static str {
    match (width, float) {
        (1, _) => r"s8|u8|char|signed\s+char|unsigned\s+char",
        (2, _) => r"s16|u16|short|unsigned\s+short",
        (8, true) => r"f64|double",
        (_, true) => r"f32|float",
        _ => r"s32|u32|int|unsigned\s+int",
    }
}

fn closing_paren(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' => return None,
            _ => {}
        }
    }
    None
}

/// Every literal in the body that says one load or store's offset: `M2C_FIELD`, `*(T *)((s8 *)ANY + K)` with any base,
/// and `p[K / N]` of a pointer to an N-byte element (func_801FF658 of request 5bcb: a float behind a nested deref;
/// computeBoundsExtents of ecaa: a cursor read at the wrong subscript).
fn offset_sites(part: &View, op: &str, old: i128, new: i128) -> Result<Vec<(Text, Edit)>, Fail> {
    let (width, float, reads) = access(op);
    let typ = type_names(width, float);
    let clean = &part.clean;
    let written = re(r"\s*(?:=(?!=)|(?:[-+*/%|^]|<<|>>)=)");
    let wrong_way = |end: usize| reads == written.match_at(slice_from(clean, end), 0).is_some();
    let mut edits = vec![];
    let type_arg = full(&format!(r"\s*(?:{typ})\s*\*\s*"));
    for (start, end) in calls(part, &cs("M2C_FIELD")) {
        let args = split_args(slice(clean, start, end));
        if args.len() != 3 || type_arg.match_at(slice(clean, start + args[1].0, start + args[1].1), 0).is_none() || wrong_way(end + 1) {
            continue;
        }
        let (x, y) = args[2];
        let arg = slice(clean, start + x, start + y);
        let lead = arg.len() - lstrip(arg).len();
        if let Some(p) = literal_change(strip(arg), start + x + lead, old, new)? {
            edits.push((vec![], p));
        }
    }
    let cast = re(&format!(r"\*\s*\(\s*(?:{typ})\s*\*\s*\)\s*\("));
    let based = re(r"^\s*\(\s*(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)");
    let tail = re(&format!(r"\+\s*({LITERAL})\s*\Z"));
    for m in finditer(&cast, clean, part.opening + 1, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = closing_paren(clean, open) else { continue };
        let inner = &clean[open + 1..close];
        if based.search(inner, 0).is_none() || wrong_way(close + 1) {
            continue;
        }
        let Some(t) = tail.search(inner, 0) else { continue };
        let (a, b) = (open + 1 + t[2].unwrap(), open + 1 + t[3].unwrap());
        if let Some(p) = literal_change(&clean[a..b], a, old, new)? {
            edits.push((vec![], p));
        }
    }
    let size = width as i128;
    if old % size == 0 && new % size == 0 {
        let pointer = re(&format!(r"\b(?:{typ})\s*\*\s*({IDENT})\s*(?=[;,)=])"));
        let mut names: Vec<Text> = finditer(&pointer, clean, 0, part.end).iter().map(|m| clean[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
        names.sort();
        names.dedup();
        for name in names {
            let subscript = re(&format!(r"(?<![\w.>]){}\s*\[\s*({LITERAL})\s*\]", st(&escape(&name))));
            for m in finditer(&subscript, clean, part.opening + 1, part.end) {
                if wrong_way(m[1].unwrap()) {
                    continue;
                }
                let (a, b) = (m[2].unwrap(), m[3].unwrap());
                if let Some(p) = literal_change(&clean[a..b], a, old / size, new / size)? {
                    edits.push((name.clone(), p));
                }
            }
        }
    }
    edits.sort_by_key(|e| e.1 .0);
    edits.dedup_by_key(|e| e.1 .0);
    Ok(edits)
}

/// One child per literal that could be a wrong row's offset (the judge picks), and before them one with every row fixed
/// through the same pointer, where that pointer has a single such literal per row (two rows of ecaa: 150 alone, 0
/// together; two other pointers read the same offsets there).
fn offset_children(part: &View, source: &[char], changes: &[Change]) -> Result<Vec<(String, Text)>, Fail> {
    let memory = full(&format!(r"(lb|lbu|lh|lhu|lw|sb|sh|sw|lwc1|swc1|ldc1|sdc1)\s+({REG}),\s*(-?{NUMBER})?\(({REG})\)"));
    let mut rows = vec![];
    for (_, left, right) in changes {
        let (Some(want), Some(have)) = (memory.match_at(left, 0), memory.match_at(right, 0)) else { return Ok(vec![]) };
        let base = g(left, &want, 4);
        if [1, 2, 4].iter().any(|&k| g(left, &want, k) != g(right, &have, k))
            || ["$sp", "$fp", "$s8", "$gp"].iter().any(|b| cs(b) == base)
        {
            return Ok(vec![]);
        }
        let number = |t: &[char], m: &[Option<usize>]| if m[6].is_some() { int(g(t, m, 3)) } else { Ok(0) };
        let (old, new) = (number(right, &have)?, number(left, &want)?);
        if old == new || !(0..=32767).contains(&old) || !(0..=32767).contains(&new) {
            return Ok(vec![]);
        }
        rows.push(offset_sites(part, &st(g(left, &want, 1)), old, new)?);
    }
    let mut out: Vec<(String, Text)> = vec![];
    if rows.len() > 1 {
        let mut keys: Vec<&Text> = rows[0].iter().map(|s| &s.0).collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let same: Vec<Vec<&Edit>> = rows.iter().map(|r| r.iter().filter(|s| s.0 == *key).map(|s| &s.1).collect()).collect();
            if same.iter().any(|r| r.len() != 1) {
                continue;
            }
            let mut all: Vec<Edit> = same.iter().map(|r| r[0].clone()).collect();
            all.sort_by_key(|e| e.0);
            all.dedup_by_key(|e| e.0);
            if all.len() == rows.len() && out.len() < MAX_SITES {
                out.push(("measured_byte_offset".to_string(), edit(source, &all)));
            }
        }
    }
    for (_, site) in rows.iter().flatten().take(MAX_SITES) {
        let child = edit(source, std::slice::from_ref(site));
        if out.iter().all(|(_, t)| *t != child) {
            out.push(("measured_byte_offset".to_string(), child));
        }
    }
    Ok(out)
}

/// Far from exact, a load or store whose only difference is its offset still names a wrong literal in the C: one child
/// per distinct offset row and pointer, with every literal that pointer reads or writes there changed together
/// (`p[0] &= M` in two arms where the target uses `1(p)`: 3015 -> 2415 with 70 other rows differing).
fn far_offsets(part: &View, source: &[char], rows: &[Row], changes: &[Change]) -> Vec<(String, Text)> {
    let memory = full(&format!(r"(lb|lbu|lh|lhu|lw|sb|sh|sw|lwc1|swc1|ldc1|sdc1)\s+({REG}),\s*(-?{NUMBER})?\(({REG})\)"));
    let mut seen: Vec<(Text, Text)> = vec![];
    let mut out: Vec<(String, Text)> = vec![];
    for (index, left, right) in changes {
        if rows[*index].0 != cs("i") || seen.iter().any(|(l, r)| l == left && r == right) {
            continue;
        }
        let (Some(want), Some(have)) = (memory.match_at(left, 0), memory.match_at(right, 0)) else { continue };
        let base = g(left, &want, 4);
        if [1, 2, 4].iter().any(|&k| g(left, &want, k) != g(right, &have, k)) || ["$sp", "$fp", "$s8", "$gp"].iter().any(|b| cs(b) == base) {
            continue;
        }
        seen.push((left.clone(), right.clone()));
        let number = |t: &[char], m: &[Option<usize>]| if m[6].is_some() { int(g(t, m, 3)) } else { Ok(0) };
        let (Ok(old), Ok(new)) = (number(right, &have), number(left, &want)) else { continue };
        if old == new || !(0..=32767).contains(&old) || !(0..=32767).contains(&new) {
            continue;
        }
        let Ok(sites) = offset_sites(part, &st(g(left, &want, 1)), old, new) else { continue };
        let mut keys: Vec<&Text> = sites.iter().map(|s| &s.0).collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let edits: Vec<Edit> = sites.iter().filter(|s| s.0 == *key).map(|s| s.1.clone()).collect();
            let child = edit(source, &edits);
            if out.len() < MAX_SITES && out.iter().all(|(_, t)| *t != child) {
                out.push(("measured_byte_offset".to_string(), child));
            }
        }
    }
    out
}

/// `variants(source, name, rows)`; `rows` are `(marker, target, candidate)`. `None` where an integer passes 128 bits.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let changes: Vec<Change> =
        rows.iter().enumerate().filter(|(_, r)| r.0 != cs(" ")).map(|(i, r)| (i, r.1.clone(), r.2.clone())).collect();
    if !changes.iter().any(|c| rows[c.0].0 == cs("i")) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    if changes.len() > 2 {
        return Some(far_offsets(&part, source, rows, &changes));
    }
    if let Some(c) = unsigned_byte_store(&part, rows, &changes).ok()? {
        if !c.is_empty() {
            return Some(vec![("measured_unsigned_byte_store".to_string(), c)]);
        }
    }
    if changes.iter().any(|(i, l, r)| rows[*i].0 != cs("i") || l == r) {
        return Some(vec![]);
    }
    let patches = call_arguments(&part, rows, &changes).ok()?;
    if !patches.is_empty() {
        return Some(vec![("measured_call_literal".to_string(), edit(source, &patches))]);
    }
    if changes.len() == 1 {
        let (index, left, right) = &changes[0];
        let patches = branch_mask(&part, rows, *index, left, right).ok()?;
        if !patches.is_empty() {
            return Some(vec![("measured_branch_mask".to_string(), edit(source, &patches))]);
        }
        let patches = byte_offset(&part, left, right).ok()?;
        if !patches.is_empty() {
            return Some(vec![("measured_byte_offset".to_string(), edit(source, &patches))]);
        }
    }
    offset_children(&part, source, &changes).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_immediate_repairs.variants" => {
            let rows: Vec<Row> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let r = variants(&text(a[0]), &text(a[1]), &rows)?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, rows: &[(&str, &str)]) -> Vec<String> {
        let rows: Vec<Row> = rows.iter().map(|(t, c)| (cs("i"), cs(t), cs(c))).collect();
        variants(&cs(source), &cs("f"), &rows).unwrap().into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn pointer_subscripts_follow_both_offset_rows() {
        let source = "void f(f32 *a) {\n    f32 *p;\n    p = a;\n    a[0] = p[5] + p[1] + p[2];\n}\n";
        let got = run(source, &[("lwc1 $f2, 0x18($a0)", "lwc1 $f2, 4($a0)"), ("lwc1 $f2, 0x1c($a0)", "lwc1 $f2, 8($a0)")]);
        assert!(got[0].contains("p[5] + p[6] + p[7]"), "{got:?}");
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn a_float_behind_a_nested_deref_gets_one_child_per_literal() {
        let read = "*(f32 *) ((s8 *) *(void **) ((s8 *) a + 4) + 0xC)";
        let source = format!("void f(void *a, f32 *o) {{\n    o[1] = {read};\n    o[2] = -{read};\n}}\n");
        let got = run(&source, &[("lwc1 $f0, 8($v0)", "lwc1 $f0, 0xc($v0)")]);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.iter().all(|c| c.matches("+ 0x8)").count() == 1), "{got:?}");
    }

    #[test]
    fn far_from_exact_an_offset_row_still_moves_its_literal() {
        let source = "void f(u8 *p, s32 a) {\n    if (a) {\n        p[0] &= 0xFE;\n    } else {\n        p[0] &= 0xFD;\n    }\n}\n";
        let got = run(source, &[("lbu $v0, 1($v1)", "lbu $v0, ($v1)"), ("sb $v0, 1($v1)", "sb $v0, ($v1)"), ("nop", "move $a0, $v0")]);
        assert!(got.iter().any(|c| c.contains("p[1] &= 0xFE") && c.contains("p[1] &= 0xFD")), "{got:?}");
    }

    #[test]
    fn a_store_leaves_reads_alone() {
        let got = run("void f(s32 *p) {\n    p[1] = p[1] + 1;\n}\n", &[("sw $t0, 8($a0)", "sw $t0, 4($a0)")]);
        assert_eq!(got, ["void f(s32 *p) {\n    p[2] = p[1] + 1;\n}\n"]);
    }
}
