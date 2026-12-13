//! measured_memory_order.py: memory-order hypotheses supported by the measured MIPS instruction sequence.
//! `resolve` is the Python callback (name -> address or `None`) as an optional closure.
//! Domain: a literal that does not fit 100 bits, where Python's `integer` would be read, makes `variants` and
//! `staged_field_masks` answer `None` (keep the Python).
use super::integer_repair_support::{edit, locals_for, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, py_int, re, rstrip, slice};
use super::repair_source_view::read;
use super::wave10_p_util::{gn, gno, gspan};
use super::wave13_c_util::{g, go, intg, txt, R};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Caps = Vec<Option<usize>>;

const REG: &str = r"\$\w+";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn pt(p: &str) -> String {
    p.replace("@I@", IDENT).replace("@N@", NUM).replace("@R@", REG)
}
fn rg(p: &str) -> Regex {
    rx(&[&cs(&pt(p))], 0)
}
/// `re.fullmatch(pattern, text)` on a pattern with the placeholders `@I@` (IDENT), `@N@` (NUM) and `@R@` (REG).
fn full(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], 0).match_at(t, 0)
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn int_or_zero(t: &[char], c: &Caps, k: usize) -> R<i128> {
    match go(t, c, k) {
        Some(x) => intg(x),
        None => Ok(0),
    }
}
fn has(t: &[char], p: &str) -> bool {
    rg(p).search(t, 0).is_some()
}
fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == &n[..])
}
fn is(t: &[char], s: &str) -> bool {
    t.iter().copied().eq(s.chars())
}
fn idents(t: &[char]) -> Vec<Text> {
    rg("@I@").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn lastch_in(t: &[char], set: &str) -> bool {
    // `t[-1:] in set`: an empty text is "in" every string
    t.last().map_or(true, |c| set.contains(*c))
}

/// `reordered_pair(source, part, rows, changed)`.
pub fn reordered_pair(source: &[char], part: &View, rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    if changed.len() != 2 || changed[1] != changed[0] + 1 {
        return Ok(None);
    }
    let (first, second) = (&rows[changed[0]], &rows[changed[1]]);
    if (&first.1, &second.1) != (&second.2, &first.2) {
        return Ok(None);
    }
    let load = format!(r"lwc1\s+({REG}),\s*({NUM})?\(({REG})\)");
    let (Some(a), Some(b)) = (full(&load, &first.1), full(&load, &second.1)) else { return Ok(None) };
    if g(&first.1, &a, 3) != g(&second.1, &b, 3) || g(&first.1, &a, 1) == g(&second.1, &b, 1) || go(&first.1, &a, 2) == go(&second.1, &b, 2) {
        return Ok(None);
    }
    let assign = |tag: &str| {
        r"(?P<@t@>@I@)\s*=\s*M2C_FIELD\s*\(\s*(?P<base@t@>@I@)\s*,\s*f32\s*\*\s*,\s*(?P<off@t@>@N@)\s*\)".replace("@t@", tag)
    };
    let pair = rg(&format!(
        r"(?:&&|\|\||[;{{])\s*\(\s*(?P<first>{})\s*,\s*(?P<second>{})(?=\s*,)",
        assign("x"),
        assign("y")
    ));
    let mut floats: Vec<Text> = vec![];
    for m in rg(r"(?<=[;{])\s*f32\s+([^;{}]+);").find_all(&part.clean) {
        for name in g(&part.clean, &m, 1).split(|&c| c == ',') {
            let name = super::wave3_m_util::strip(name);
            if full("@I@", name).is_some() {
                floats.push(name.to_vec());
            }
        }
    }
    let a2 = int_or_zero(&second.1, &b, 2)?;
    let a1 = int_or_zero(&first.1, &a, 2)?;
    let mut candidates: Vec<Text> = vec![];
    for m in finditer(&pair, &part.clean, part.opening + 1, part.end) {
        let n = |k: &str| gn(&part.clean, &m, &pair, k);
        let (x, y) = (n("x"), n("y"));
        if !floats.contains(&x) || !floats.contains(&y) {
            continue;
        }
        let (bx, by) = (n("basex"), n("basey"));
        if x == y || bx != by || bx == x || bx == y {
            continue;
        }
        if (intg(&n("offx"))?, intg(&n("offy"))?) != (a2, a1) {
            continue;
        }
        if [&x, &y].iter().any(|v| has(&part.body(), &format!(r"(?&)\s*{}\b", esc(v)))) {
            continue;
        }
        let (fs, fe) = gspan(&m, &pair, "first").unwrap();
        let (ss, se) = gspan(&m, &pair, "second").unwrap();
        if has(slice(source, fs, se), r"/[*/]") {
            continue;
        }
        candidates.push(edit(source, &[(fs, fe, source[ss..se].to_vec()), (ss, se, source[fs..fe].to_vec())]));
    }
    Ok(if candidates.len() == 1 { candidates.pop() } else { None })
}

/// `reset_call(rows, changed)`: the callee's name.
pub fn reset_call(rows: &[Row], changed: &[usize]) -> Option<Text> {
    if changed.len() != 4 || changed[3] - changed[0] != 4 {
        return None;
    }
    let window = &rows[changed[0]..=changed[3]];
    let target: Vec<&Text> = window.iter().map(|r| &r.1).filter(|t| !t.is_empty()).collect();
    let prior: Vec<&Text> = window.iter().map(|r| &r.2).filter(|t| !t.is_empty()).collect();
    if target.len() != 3 || prior.len() != 3 || target.iter().zip(prior.iter().rev()).any(|(a, b)| a != b) {
        return None;
    }
    let call = full(r"jal\s+(@I@)", prior[1])?;
    let reset = full(r"move\s+(\$s[0-7]),\s*\$zero", prior[0])?;
    if has(prior[2], &format!(r"{}\b", esc(g(prior[0], &reset, 1)))) {
        return None;
    }
    Some(g(prior[1], &call, 1).to_vec())
}

/// `reset_after_call(source, part, rows, changed)`.
pub fn reset_after_call(source: &[char], part: &View, rows: &[Row], changed: &[usize]) -> Option<Text> {
    let callee = reset_call(rows, changed)?;
    let pattern = rg(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<reset>(?P<name>@I@)\s*=\s*0\s*;)(?P<gap>\s+)(?P<callee>{})\s*\(",
        txt(&callee)
    ));
    let directives: Vec<Text> = rg(r"(?m)^[ \t]*#\s*define[^\n]*").find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let region = slice(source, part.opening, part.end);
    let macros: Vec<Text> = rg(r"(?m)^\s*#\s*(?:define|undef)\s+(@I@)").find_all(region).iter().map(|m| g(region, m, 1).to_vec()).collect();
    let joined: Text = directives.join(&'\n');
    let external = idents(&joined);
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let name = gn(&part.clean, &hit, &pattern, "name");
        let hs = hit[0].unwrap();
        let prefix = rstrip(slice(&part.clean, part.opening + 1, hs));
        if prefix.is_empty()
            || !";{}".contains(*prefix.last().unwrap())
            || external.contains(&name)
            || external.contains(&callee)
            || !locals_for(part).iter().any(|d| d.name(part) == &name[..])
        {
            continue;
        }
        let he = hit[1].unwrap();
        let Some(end) = close_paren(&part.clean, he - 1) else { continue };
        if part.clean.get(end) != Some(&';') || has(slice(&part.clean, he, end), &format!(r"\b{}\b", txt(&name))) {
            continue;
        }
        let reset_start = gspan(&hit, &pattern, "reset").unwrap().0;
        let used = idents(slice(&part.clean, reset_start, end + 1));
        if macros.iter().any(|m| used.contains(m)) {
            continue;
        }
        let callee_start = gspan(&hit, &pattern, "callee").unwrap().0;
        let statement = slice(source, callee_start, end + 1);
        let (gs, ge) = gspan(&hit, &pattern, "gap").unwrap();
        let gap = &source[gs..ge];
        if has(gap, r"/[*/]|#") {
            continue;
        }
        let mut replacement = statement.to_vec();
        replacement.extend_from_slice(gap);
        replacement.extend_from_slice(slice(source, reset_start, gspan(&hit, &pattern, "reset").unwrap().1));
        return Some(edit(source, &[(reset_start, end + 1, replacement)]));
    }
    None
}

/// `_earlier_word_load(rows, changed)`: the `lw` match of the earlier row (value, offset text, pointer).
fn earlier_word_load(rows: &[Row], changed: &[usize]) -> Option<(Text, Option<Text>, Text)> {
    if changed.len() != 2 {
        return None;
    }
    let (first, last) = (changed[0], changed[1]);
    let (earlier, later) = (&rows[first], &rows[last]);
    if !is(&earlier.0, "o") || !is(&later.0, "o") || !earlier.2.is_empty() || !later.1.is_empty() || earlier.1 != later.2 || last - first != 3 {
        return None;
    }
    let m = full(r"lw (@R@),\s*(@N@)?\((@R@)\)", &earlier.1)?;
    Some((g(&earlier.1, &m, 1).to_vec(), go(&earlier.1, &m, 2).map(|x| x.to_vec()), g(&earlier.1, &m, 3).to_vec()))
}

type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

#[allow(clippy::too_many_arguments)]
fn flags_before_publish(part: &View, rows: &[Row], first: usize, last: usize, value: &[char], offset: i128, pointer: &[char], resolve: Resolve) -> R<Option<Text>> {
    if !is(pointer, "$v0") || first < 2 || last + 2 >= rows.len() {
        return Ok(None);
    }
    let Some(callee) = full(r"jal\s+(@I@)", &rows[first - 2].1) else { return Ok(None) };
    let Some(high) = full(r"lui (@R@), %hi\((@I@)\)", &rows[first + 1].1) else { return Ok(None) };
    let (h1, h2) = (g(&rows[first + 1].1, &high, 1), g(&rows[first + 1].1, &high, 2));
    if h1 == pointer || h1 == value {
        return Ok(None);
    }
    let want = cs(&format!("sw {}, %lo({})({})", txt(pointer), txt(h2), txt(h1)));
    if rows[first + 2].1 != want {
        return Ok(None);
    }
    let imm = full(&format!(r"ori {0}, {0}, (@N@)", esc(value)), &rows[last + 1].1);
    let mut store_row = last + 2;
    if store_row + 1 < rows.len() && is(&rows[store_row].0, " ") && full(r"lw \$ra, @N@\(\$sp\)", &rows[store_row].1).is_some() {
        store_row += 1;
    }
    let low = full(&format!(r"sw {}, (@N@)?\(\$v0\)", esc(value)), &rows[store_row].1);
    let (Some(imm), Some(low)) = (imm, low) else { return Ok(None) };
    if int_or_zero(&rows[store_row].1, &low, 1)? != offset {
        return Ok(None);
    }
    let callee_name = g(&rows[first - 2].1, &callee, 1);
    let pattern = rg(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<ptr>@I@) = {}\([^;\n]+\);\n(?P<publish>[ \t]*M2C_FIELD\(&(?P<global>@I@), void \*\*, (?P<dest>@N@)\) = (?P=ptr);)\n(?P=indent)(?P<field>M2C_FIELD\((?P=ptr), s32 \*, (?P<offset>@N@)\)) = \(s32\) \((?P=field) \| (?P<mask>@N@)\);",
        txt(callee_name)
    ));
    let imm_val = intg(g(&rows[last + 1].1, &imm, 1))?;
    let mut matches: Vec<Caps> = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let n = |k: &str| gn(&part.clean, &hit, &pattern, k);
        if intg(&n("offset"))? != offset || intg(&n("mask"))? != imm_val {
            continue;
        }
        let dest = intg(&n("dest"))?;
        if let Some(resolve) = resolve {
            let (base, address) = (resolve(&n("global")), resolve(h2));
            match (base, address) {
                (Some(b), Some(a)) if b + dest == a => {}
                _ => continue,
            }
        } else if dest != 0 || n("global") != h2 {
            continue;
        }
        matches.push(hit);
    }
    if matches.len() != 1 {
        return Ok(None);
    }
    let hit = &matches[0];
    let fresh = "__repair_before_publish";
    if contains(&part.source, fresh) {
        return Ok(None);
    }
    let n = |k: &str| gn(&part.clean, hit, &pattern, k);
    let indent = txt(&n("indent"));
    let field = txt(&n("field"));
    let capture = cs(&format!("{indent}{fresh} = {field};\n"));
    let assignment = cs(&format!(" = {fresh} | {};", txt(&n("mask"))));
    let publish_start = gspan(hit, &pattern, "publish").unwrap().0;
    let field_end = gspan(hit, &pattern, "field").unwrap().1;
    Ok(Some(edit(
        &part.source,
        &[
            (part.opening + 1, part.opening + 1, cs(&format!("\n{indent}s32 {fresh};\n"))),
            (publish_start, publish_start, capture),
            (field_end, hit[1].unwrap(), assignment),
        ],
    )))
}

#[allow(clippy::too_many_arguments)]
fn link_before_clears(part: &View, name: &[char], rows: &[Row], first: usize, last: usize, value: &[char], offset: i128, pointer: &[char]) -> R<Option<Text>> {
    if !is(pointer, "$a1") || first == 0 || last + 3 >= rows.len() {
        return Ok(None);
    }
    let clears: Vec<Option<Caps>> = [(first - 1, "sw"), (first + 1, "sh"), (first + 2, "sh")]
        .iter()
        .map(|&(row, op)| full(&format!(r"{op} \$zero, (@N@)?\(\$a0\)"), &rows[row].1))
        .collect();
    let store_link = full(&format!(r"sw {}, (@N@)?\(\$a0\)", esc(value)), &rows[last + 1].1);
    let set_tail = full(r"sw \$a0, (@N@)?\(\$a1\)", &rows[last + 3].1);
    let (Some(store_link), Some(set_tail)) = (store_link, set_tail) else { return Ok(None) };
    if clears.iter().any(|c| c.is_none()) || !is(&rows[last + 2].1, "jr $ra") {
        return Ok(None);
    }
    if offset != int_or_zero(&rows[last + 3].1, &set_tail, 1)? {
        return Ok(None);
    }
    let head_text = &part.clean[..part.opening];
    let sig = rg(&format!(r"\bvoid {}\(void \*(?P<node>@I@), void \*(?P<list>@I@)\)\s*$", esc(name)));
    let Some(signature) = sig.search(head_text, 0) else { return Ok(None) };
    let node = txt(&gn(head_text, &signature, &sig, "node"));
    let head = txt(&gn(head_text, &signature, &sig, "list"));
    let pattern = rg(&format!(
        r"(?m)^(?P<indent>[ \t]*)M2C_FIELD\({node}, s32 \*, (?P<word>@N@)\) = 0;\n(?P<clears>[ \t]*M2C_FIELD\({node}, s16 \*, (?P<h1>@N@)\) = 0;\n[ \t]*M2C_FIELD\({node}, s16 \*, (?P<h2>@N@)\) = 0;\n)[ \t]*M2C_FIELD\({node}, void \*\*, (?P<link>@N@)\) = (?P<read>\(void \*\) (?P<field>M2C_FIELD\({head}, void \*\*, (?P<old>@N@)\)));\n[ \t]*M2C_FIELD\({head}, void \*\*, (?P<tail>@N@)\) = {node};"
    ));
    let sites = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if sites.len() != 1 {
        return Ok(None);
    }
    let hit = &sites[0];
    let mut expected = vec![];
    for (k, row) in [(0usize, first - 1), (1, first + 1), (2, first + 2)] {
        expected.push(int_or_zero(&rows[row].1, clears[k].as_ref().unwrap(), 1)?);
    }
    expected.push(int_or_zero(&rows[last + 1].1, &store_link, 1)?);
    expected.push(offset);
    expected.push(offset);
    for (key, want) in ["word", "h1", "h2", "link", "old", "tail"].iter().zip(&expected) {
        if intg(&gn(&part.clean, hit, &pattern, key))? != *want {
            return Ok(None);
        }
    }
    let fresh = "__repair_previous_link";
    if contains(&part.source, fresh) {
        return Ok(None);
    }
    let indent = txt(&gn(&part.clean, hit, &pattern, "indent"));
    let cs_ = gspan(hit, &pattern, "clears").unwrap().0;
    let field = txt(&gn(&part.clean, hit, &pattern, "field"));
    let (rs, re_) = gspan(hit, &pattern, "read").unwrap();
    Ok(Some(edit(
        &part.source,
        &[
            (part.opening + 1, part.opening + 1, cs(&format!("\n{indent}void *{fresh};\n"))),
            (cs_, cs_, cs(&format!("{indent}{fresh} = {field};\n"))),
            (rs, re_, cs(fresh)),
        ],
    )))
}

fn measured_snapshot(part: &View, name: &[char], rows: &[Row], changed: &[usize], resolve: Resolve, header: &[char]) -> R<Option<Text>> {
    let Some(moved) = earlier_word_load(rows, changed) else { return Ok(None) };
    let body = part.body();
    if !contains(body, "M2C_FIELD")
        || has(body, r"\b(?:asm|__asm__|volatile)\b")
        || contains(header, "__repair_before_publish")
        || contains(header, "__repair_previous_link")
    {
        return Ok(None);
    }
    let offset = match &moved.1 {
        Some(t) => intg(t)?,
        None => 0,
    };
    let (first, last) = (changed[0], changed[1]);
    if let Some(t) = flags_before_publish(part, rows, first, last, &moved.0, offset, &moved.2, resolve)? {
        return Ok(Some(t));
    }
    link_before_clears(part, name, rows, first, last, &moved.0, offset, &moved.2)
}

fn stage_scan_sentinel(part: &View, header: &[char], rows: &[Row], changed: &[usize]) -> R<Option<Text>> {
    let fresh = "__repair_scan_sentinel";
    let mut both = part.source.clone();
    both.extend_from_slice(header);
    if changed.len() != 2 || changed[1] != changed[0] + 2 || contains(&both, fresh) || has(part.body(), r"\b(?:volatile|goto|asm|__asm__)\b") {
        return Ok(None);
    }
    let (begin, end) = (changed[0], changed[1]);
    let (old, new) = (&rows[begin], &rows[end]);
    if !is(&old.0, "o") || !is(&new.0, "o") || !old.1.is_empty() || !new.2.is_empty() || old.2 != new.1 {
        return Ok(None);
    }
    let Some(mv) = full(r"move (@R@), (@R@)", &new.1) else { return Ok(None) };
    let Some(sentinel) = full(r"addiu (\$\w+), \$zero, -(?:1|0x1)", &rows[begin + 1].1) else { return Ok(None) };
    let sent = g(&rows[begin + 1].1, &sentinel, 1).to_vec();
    if sent == g(&new.1, &mv, 1) || sent == g(&new.1, &mv, 2) {
        return Ok(None);
    }
    let ptr_register = esc(g(&new.1, &mv, 1));
    let witness = format!(r"lw (?P<value>@R@), (?P<offset>@N@)\({ptr_register}\)");
    let mut offsets: Vec<i128> = vec![];
    let upto = (rows.len() - 1).min(end + 28);
    for i in end + 1..upto {
        let target = &rows[i].1;
        let wr = rx(&[&cs("(?:"), &cs(&pt(&witness)), &cs(r")\Z")], 0);
        if let Some(load) = wr.match_at(target, 0) {
            let value = gn(target, &load, &wr, "value");
            if full(&format!(r"bne {}, {}, @N@", esc(&value), esc(&sent)), &rows[i + 1].1).is_some() {
                let o = intg(&gn(target, &load, &wr, "offset"))?;
                if !offsets.contains(&o) {
                    offsets.push(o);
                }
            }
        }
    }
    if offsets.len() != 1 {
        return Ok(None);
    }
    let offset = offsets[0];
    let looprx = rg(r"(?m)^(?P<indent>[ \t]*)(?P<ptr>@I@) = @I@;\n[ \t]*do\s*\{");
    let mut candidates: Vec<Text> = vec![];
    for hit in finditer(&looprx, &part.clean, part.opening + 1, part.end) {
        let ptr = txt(&gn(&part.clean, &hit, &looprx, "ptr"));
        let hs = hit[0].unwrap();
        let prefix = rstrip(slice(&part.clean, part.opening + 1, hs));
        if !prefix.is_empty() && !";{}".contains(*prefix.last().unwrap()) {
            continue;
        }
        let Some(brace) = close(&part.clean, hit[1].unwrap() - 1, '{', '}') else { continue };
        let field = format!(r"M2C_FIELD\({ptr}, s32 \*, (?P<off>@N@)\)");
        let cond = rg(&format!(r"\s*while \((?P<load>{field}|@I@) != (?P<literal>-1)\);"));
        let after = &part.clean[brace..];
        let Some(condition) = cond.match_at(after, 0) else { continue };
        let wanted = if let Some(off) = gno(after, &condition, &cond, "off") {
            off
        } else {
            let local = esc(&gn(after, &condition, &cond, "load"));
            let readrx = rg(&format!(r"\b{local} = {field};\s*$"));
            let region = slice(&part.clean, hit[1].unwrap(), brace - 1);
            let Some(read) = readrx.search(region, 0) else { continue };
            gn(region, &read, &readrx, "off")
        };
        if intg(&wanted)? != offset {
            continue;
        }
        let before = &part.clean[..hs];
        if !has(before, &format!(r"(?m)^[ \t]*(?:void|s32)\s*\*\s*{}\s*;", ptr)) {
            continue;
        }
        let indent = txt(&gn(&part.clean, &hit, &looprx, "indent"));
        let start_decl = part.opening + 1;
        let site = brace + gspan(&condition, &cond, "literal").unwrap().0;
        candidates.push(edit(
            &part.source,
            &[
                (start_decl, start_decl, cs(&format!("\n    s32 {fresh};"))),
                (hs, hs, cs(&format!("{indent}{fresh} = -1;\n"))),
                (site, site + 2, cs(fresh)),
            ],
        ));
    }
    Ok(if candidates.len() == 1 { candidates.pop() } else { None })
}

/// `_mask_load_sites(rows)`: the (offset, mask) pairs the target's word loads show.
fn mask_load_sites(rows: &[Row]) -> R<Vec<(i128, i128)>> {
    let mut out: Vec<(i128, i128)> = vec![];
    for i in 0..rows.len().saturating_sub(2) {
        let (before, word, after) = (&rows[i], &rows[i + 1], &rows[i + 2]);
        if !before.1.is_empty() || !after.2.is_empty() || before.2 != after.1 || full(r"move \$a[0-3], \$zero", &after.1).is_none() {
            continue;
        }
        let Some(read) = full(r"lw (@R@), (@N@)?\((@R@)\)", &word.1) else { continue };
        if word.1 != word.2 {
            continue;
        }
        let following: Vec<&Text> = rows[i + 3..(i + 9).min(rows.len())].iter().map(|r| &r.1).filter(|t| !t.is_empty()).collect();
        for k in 0..following.len().saturating_sub(1) {
            let (prep, mask) = (following[k], following[k + 1]);
            if let Some(constant) = full(r"addiu (@R@), \$zero, (-@N@)", prep) {
                let reg = txt(g(&word.1, &read, 1));
                if txt(mask) == format!("and {reg}, {reg}, {}", txt(g(prep, &constant, 1))) {
                    let off = int_or_zero(&word.1, &read, 2)?;
                    let v = intg(&g(prep, &constant, 2)[1..])?;
                    let site = (off, !(-v));
                    if !out.contains(&site) {
                        out.push(site);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// `staged_field_masks(source, name, rows, header='')`: `[(family, new_source)]`.
pub fn staged_field_masks(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> R<Vec<(String, Text)>> {
    let sites = mask_load_sites(rows)?;
    if sites.is_empty() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let field_types = [("FIELD", r"s32", "(*(T*)((u8*)(p)+(o)))", "(p,T,o)"), ("M2C_FIELD", r"s32\s*\*", "(*(type_ptr)((s8*)(expr)+(offset)))", "(expr,type_ptr,offset)")];
    let mut macros: Vec<String> = vec![];
    for (macro_name, typ, dereference, params) in field_types {
        let directives = rg(&format!(r"(?m)^[ \t]*#\s*(define|undef)\s+{macro_name}\b([^\n]*)")).find_all(&context);
        if directives.len() == 1 {
            let d = &directives[0];
            let (kind, rest) = (g(&context, d, 1), g(&context, d, 2));
            let squashed: Text = rest.iter().copied().filter(|c| !crate::scan::py_isspace(*c)).collect();
            if is(kind, "define") && rest.first() == Some(&'(') && txt(&squashed) == format!("{params}{dereference}") {
                macros.push(format!(r"{macro_name}\s*\(\s*@I@\s*,\s*{typ}\s*,"));
            }
        }
    }
    if macros.is_empty() {
        return Ok(vec![]);
    }
    let access = macros.join("|");
    let pattern = rg(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<var>@I@)\s*=\s*(?:{access})\s*(?P<offset>@N@)\s*\)(?P<operator>\s*&\s*)~(?P<mask>@N@)\s*;"
    ));
    let signed: Vec<(Text, usize)> = locals_for(&part).iter().filter(|d| is(d.type_(&part), "s32")).map(|d| (d.name(&part).to_vec(), d.start)).collect();
    let mut result: Vec<(String, Text)> = vec![];
    for m in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let n = |k: &str| gn(&part.clean, &m, &pattern, k);
        let var = n("var");
        let key = (intg(&n("offset"))?, intg(&n("mask"))?);
        let ms = m[0].unwrap();
        let declared = signed.iter().rev().find(|(k, _)| *k == var).map_or(part.end, |x| x.1);
        if !sites.contains(&key) || declared >= ms || !lastch_in(rstrip(&part.clean[..ms]), ";{}") {
            continue;
        }
        let (start, stop) = gspan(&m, &pattern, "operator").unwrap();
        if source[start..stop] == n("operator")[..] {
            let indent = txt(&n("indent"));
            result.push(("staged_field_mask".to_string(), edit(source, &[(start, stop, cs(&format!(";\n{indent}{} &= ", txt(&var))))])));
        }
    }
    result.truncate(4);
    Ok(result)
}

fn publish_after_empty_loop(part: &View, name: &[char], rows: &[Row], changed: &[usize], resolve: Resolve, header: &[char]) -> R<Option<Text>> {
    let (init, earlier, later) = (changed[0], changed[1], changed[2]);
    if !is(&rows[init].0, "i") || init + 6 >= earlier || contains(header, "__repair_before_publish") {
        return Ok(None);
    }
    let initial = full(r"addiu \$v1, \$zero, (@N@)", &rows[init].1);
    let previous = full(r"addiu \$v1, \$zero, (@N@)", &rows[init].2);
    let bound = full(r"sltiu \$v0, \$v0, (@N@)", &rows[init + 3].1);
    let (Some(initial), Some(previous), Some(bound)) = (initial, previous, bound) else { return Ok(None) };
    let (it, pt_, bt) = (g(&rows[init].1, &initial, 1), g(&rows[init].2, &previous, 1), g(&rows[init + 3].1, &bound, 1));
    let (iv, pv, bv) = (intg(it)?, intg(pt_)?, intg(bt)?);
    let increment = "addiu $v1, $v1, 1";
    if iv + 1 != pv
        || !(0 <= iv && iv < bv && bv < 256)
        || !(is(&rows[init + 1].1, increment) && is(&rows[init + 2].1, "andi $v0, $v1, 0xff") && is(&rows[init + 5].1, increment))
        || !rows[init + 4].1.starts_with(&cs("bnez $v0, "))
    {
        return Ok(None);
    }
    let Some(snapshot) = measured_snapshot(part, name, rows, &[earlier, later], resolve, header)? else { return Ok(None) };
    let Some(updated) = view(&snapshot, name) else { return Ok(None) };
    let body = updated.body().to_vec();
    let lp = rg(r"(?m)^(?P<indent>[ \t]*)(?P<counter>@I@) = (?P<init>@N@);\s*do \{\s*(?P=counter) \+= 1;\s*\} while \(\(u32\) \((?P=counter) & 0xFF\) < (?P<bound>@N@)[Uu]\);");
    let Some(m) = lp.search(&body, 0) else { return Ok(None) };
    if intg(&gn(&body, &m, &lp, "init"))? != pv || intg(&gn(&body, &m, &lp, "bound"))? != bv {
        return Ok(None);
    }
    let var = txt(&gn(&body, &m, &lp, "counter"));
    if rg(&format!(r"\b{var}\b")).find_all(&body).len() != 4 || !has(&body, &format!(r"\bs32\s+{var}\s*;")) {
        return Ok(None);
    }
    let indent = txt(&gn(&body, &m, &lp, "indent"));
    let block = format!(
        "{indent}{var} = {};\n{indent}do {{\n{indent}    {var}++;\n{indent}}} while ((u8){var} < {});\n{indent}{var}++;",
        txt(it),
        txt(&gn(&body, &m, &lp, "bound"))
    );
    let start = updated.opening + 1;
    Ok(Some(edit(&snapshot, &[(start + m[0].unwrap(), start + m[1].unwrap(), cs(&block))])))
}

fn preheader_global_store_order(part: &View, rows: &[Row], changed: &[usize], header: &[char]) -> Option<Text> {
    if changed.len() != 4 || changed != [changed[0], changed[0] + 1, changed[0] + 2, changed[0] + 3] {
        return None;
    }
    let one = |k: usize| &rows[changed[k]].1;
    let (reset_hi, reset_lo, publish_hi, publish_lo) = (one(0), one(1), one(2), one(3));
    let prior = [&rows[changed[0]].2, &rows[changed[1]].2, &rows[changed[2]].2, &rows[changed[3]].2];
    if *prior[0] != *publish_hi || *prior[1] != *publish_lo || *prior[2] != *reset_hi || *prior[3] != *reset_lo {
        return None;
    }
    let reset = full(r"sw \$zero, %lo\((@I@)\)\(\$at\)", reset_lo)?;
    let publish = full(r"sw \$a[0-3], %lo\((@I@)\)\(\$at\)", publish_lo)?;
    let (clear, pointer) = (g(reset_lo, &reset, 1).to_vec(), g(publish_lo, &publish, 1).to_vec());
    if clear == pointer || *reset_hi != cs(&format!("lui $at, %hi({})", txt(&clear))) || *publish_hi != cs(&format!("lui $at, %hi({})", txt(&pointer))) {
        return None;
    }
    let (c, p) = (txt(&clear), txt(&pointer));
    let shape = rg(&format!(
        r"(?m)^(?P<indent>[ \t]*){p}\s*=\s*&(?P<address>@I@)\s*;\s*(?P<cursor>@I@)\s*=\s*&(?P=address)\s*;\s*(?P<counter>@I@)\s*=\s*0\s*;\s*(?P<clear>{c}\s*=\s*0\s*;)\s*(?=do\s*\{{)"
    ));
    let hits = finditer(&shape, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return None;
    }
    let hit = &hits[0];
    let n = |k: &str| txt(&gn(&part.clean, hit, &shape, k));
    let (address, cursor, counter) = (n("address"), n("cursor"), n("counter"));
    let mut distinct = vec![address.clone(), cursor.clone(), counter.clone(), c.clone(), p.clone()];
    distinct.sort();
    distinct.dedup();
    if distinct.len() != 5 {
        return None;
    }
    let hs = hit[0].unwrap();
    let declarations = &part.clean[..part.opening];
    let prefix = rstrip(slice(&part.clean, part.opening + 1, hs));
    if prefix.contains(&'{')
        || prefix.contains(&'}')
        || prefix.last() != Some(&';')
        || !has(declarations, &format!(r"\bextern\s+s32\s+{c}\s*;"))
        || !has(declarations, &format!(r"\bextern\s+s32\s*\*\s*{p}\s*;"))
        || !has(declarations, &format!(r"\bextern\s+s32\s*\*\s*{address}\s*;"))
        || !has(prefix, &format!(r"(?m)^[ \t]*s32\s*\*\s*{cursor}\s*;"))
        || !has(prefix, &format!(r"(?m)^[ \t]*s32\s+{counter}\s*;"))
    {
        return None;
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let names = [address.as_str(), cursor.as_str(), counter.as_str(), c.as_str(), p.as_str(), "s32"].join("|");
    if has(&context, &format!(r"(?m)^\s*#\s*define\s+(?:{names})\b")) || has(&context, r"\b(?:volatile|asm|__asm__|_Atomic|goto)\b") {
        return None;
    }
    if has(slice(&part.source, hs, hit[1].unwrap()), r"/[*/]") {
        return None;
    }
    let indent = gn(&part.clean, hit, &shape, "indent");
    let (start, end) = gspan(hit, &shape, "clear").unwrap();
    let line_start = part.source[hs..start.min(part.source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| hs + i + 1);
    if part.source[line_start..start] != indent[..] || part.source.get(end) != Some(&'\n') {
        return None;
    }
    let statement = part.source[line_start..end + 1].to_vec();
    Some(edit(&part.source, &[(line_start, end + 1, vec![]), (hs, hs, statement)]))
}

fn indexed_base_before_stride(part: &View, rows: &[Row], changed: &[usize], header: &[char]) -> R<Option<Text>> {
    if changed.len() != 5 {
        return Ok(None);
    }
    let i = changed[0];
    if changed != [i, i + 1, i + 3, i + 4, i + 5] || i + 8 >= rows.len() {
        return Ok(None);
    }
    let Some(symbol) = full(r"lui \$v0, %hi\((@I@)\)", &rows[i].1) else { return Ok(None) };
    let name = txt(g(&rows[i].1, &symbol, 1));
    let w = &rows[i..i + 9];
    let t = |k: usize| txt(&w[k].1);
    let scaled = full(r"sll (\$s[0-7]), \$v0, 3", &w[7].1);
    let ok = txt(&w[0].2) == format!("lui $a0, %hi({name})")
        && t(1) == format!("lw $v0, %lo({name})($v0)")
        && txt(&w[1].2) == format!("lw $a0, %lo({name})($a0)")
        && full(r"andi \$v1, \$s[0-7], 0xffff", &w[2].1).is_some()
        && is(&w[3].0, "o") && w[3].1.is_empty() && is(&w[3].2, "sll $v0, $v1, 2")
        && is(&w[4].0, "r") && is(&w[4].1, "lw $a0, ($v0)") && is(&w[4].2, "lw $a0, ($a0)")
        && is(&w[5].0, "o") && is(&w[5].1, "sll $v0, $v1, 2") && w[5].2.is_empty()
        && is(&w[6].1, "addu $v0, $v0, $v1");
    let Some(scaled) = scaled else { return Ok(None) };
    if !ok || t(8) != format!("addu $v1, {}, $a0", txt(g(&w[7].1, &scaled, 1))) {
        return Ok(None);
    }
    let shape = rg(&format!(
        r"(?m)^@I@:\s*\n(?P<indent>[ \t]+)(?P<stride>@I@)\s*=\s*\(\s*(?P<counter>@I@)\s*&\s*(?P<mask>@N@)\s*\)\s*\*\s*(?P<factor>@N@)\s*;\s*(?P<cursor>@I@)\s*=\s*(?P=stride)\s*\+\s*(?P<load>M2C_FIELD\(\s*{name}\s*,\s*s32\s*\*\s*,\s*0\s*\))\s*;"
    ));
    let hits = finditer(&shape, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 {
        return Ok(None);
    }
    let hit = &hits[0];
    let n = |k: &str| gn(&part.clean, hit, &shape, k);
    if intg(&n("mask"))? != 0xFFFF || intg(&n("factor"))? != 40 {
        return Ok(None);
    }
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    let (counter, cursor, stride) = (txt(&n("counter")), txt(&n("cursor")), txt(&n("stride")));
    let names = [name.as_str(), counter.as_str(), cursor.as_str(), stride.as_str()].join("|");
    if has(&context, r"\brepair_index_base\b")
        || has(part.body(), r"\b(?:volatile|asm|__asm__)\b")
        || has(&context, &format!(r"(?m)^\s*#\s*define\s+(?:{names}|s32)\b"))
        || has(&context, r"\btypedef\b[^;\n]*\bvolatile\b[^;\n]*\bs32\s*;")
        || has(&context, &format!(r"\bvolatile\b[^;{{}}\n]*\b(?:{names})\b"))
    {
        return Ok(None);
    }
    let body = part.body();
    let drx = rg(&format!(r"(?m)^(?P<indent>[ \t]*)s32\s+{stride}\s*;"));
    let Some(declaration) = drx.search(body, 0) else { return Ok(None) };
    if !has(&part.clean[..part.opening], &format!(r"\bextern\s+void\s*\*\s*{name}\s*;")) {
        return Ok(None);
    }
    let at = gspan(hit, &shape, "indent").unwrap().0;
    let declare = part.opening + 1 + declaration[1].unwrap();
    let (ls, le) = gspan(hit, &shape, "load").unwrap();
    let load = txt(&part.source[ls..le]);
    let dindent = txt(&gn(body, &declaration, &drx, "indent"));
    let hindent = txt(&n("indent"));
    Ok(Some(edit(
        &part.source,
        &[
            (declare, declare, cs(&format!("\n{dindent}s32 repair_index_base;"))),
            (at, at, cs(&format!("{hindent}repair_index_base = {load};\n"))),
            (ls, le, cs("repair_index_base")),
        ],
    )))
}

/// `variants(source, name, rows, *, resolve=None, header='')`: `[(family, new_source)]`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], rows: &[Row], resolve: Resolve, header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, rows, resolve, header).ok()
}

fn run(source: &[char], name: &[char], rows: &[Row], resolve: Resolve, header: &[char]) -> R<Vec<(String, Text)>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| !is(&r.0, " ")).map(|(i, _)| i).collect();
    if !(2..=5).contains(&changed.len()) {
        return Ok(vec![]);
    }
    let one = |family: &str, t: Option<Text>| -> Vec<(String, Text)> { t.filter(|t| !t.is_empty()).map(|t| vec![(family.to_string(), t)]).unwrap_or_default() };
    let Some(part) = view(source, name) else {
        if let Some(p) = read(source, name) {
            return Ok(one("measured_call_reset_order", reset_after_call(source, &p, rows, &changed)));
        }
        return Ok(vec![]);
    };
    if changed.len() == 5 {
        return Ok(one("measured_indexed_base_before_stride", indexed_base_before_stride(&part, rows, &changed, header)?));
    }
    if changed.len() == 3 {
        return Ok(one("measured_empty_loop_before_publish", publish_after_empty_loop(&part, name, rows, &changed, resolve, header)?));
    }
    if let Some(t) = stage_scan_sentinel(&part, header, rows, &changed)? {
        return Ok(one("measured_scan_sentinel_order", Some(t)));
    }
    if let Some(t) = measured_snapshot(&part, name, rows, &changed, resolve, header)? {
        return Ok(one("measured_earlier_word_load", Some(t)));
    }
    if let Some(t) = preheader_global_store_order(&part, rows, &changed, header) {
        return Ok(one("measured_preheader_global_stores", Some(t)));
    }
    if let Some(t) = reordered_pair(source, &part, rows, &changed)? {
        return Ok(one("measured_comma_load_order", Some(t)));
    }
    Ok(one("measured_call_reset_order", reset_after_call(source, &part, rows, &changed)))
}

fn decode_rows(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_memory_order.variants" => {
            let rows = decode_rows(a[2]);
            let table: Option<Vec<(Text, i128)>> = (a[3] != "none").then(|| {
                items(a[3]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &rows, if table.is_some() { Some(&f) } else { None }, &text(a[4]));
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "measured_memory_order.staged_field_masks" => {
            let rows = decode_rows(a[2]);
            let Ok(r) = staged_field_masks(&text(a[0]), &text(a[1]), &rows, &text(a[3])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
