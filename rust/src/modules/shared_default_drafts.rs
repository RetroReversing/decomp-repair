//! shared_default_drafts.py: recover a switch whose default block contains cases emitted outside the switch by m2c.
//! Public Python-named functions: `applies(asm)`, `rewrite(source, name, asm, data, context='')` and
//! `explicit_default_labels(source, name, asm, data)`. `Err(())` is "keep the Python": Python's `integer` raises on a
//! literal that is no number (or Rust's `i128` cannot hold it), and `abi_register_names` hands over a non-ASCII digit.
use super::csource::{splitlines, sub};
use super::escape;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::abi_register_names;
use super::pattern_repairs::{group, re, re_m, rstrip, slice, slice_from, span};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const TARGET: &str = r"\.L\w+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}
fn contains(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}
fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}
fn split_ws(t: &[char]) -> Vec<Text> {
    t.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()).map(|x| x.to_vec()).collect()
}

/// `_instructions(asm)`: the code lines and the label of each line index.
pub fn instructions(asm: &[char]) -> R<(Vec<Text>, BTreeMap<Text, usize>)> {
    let text = abi_register_names(asm).ok_or(())?;
    let mut lines: Vec<Text> = vec![];
    let mut labels: BTreeMap<Text, usize> = BTreeMap::new();
    let address = re(r"\s*/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]{8})\s+[0-9A-Fa-f]+\s*\*/");
    let comments = re(r"/\*.*?\*/|#.*");
    let target = format!("{TARGET}:");
    for raw in splitlines(&text) {
        if let Some(a) = address.match_at(raw, 0) {
            let mut key = t_of(".L");
            key.extend(group(raw, &a, 1).iter().map(|c| c.to_ascii_uppercase()));
            labels.entry(key).or_insert(lines.len());
        }
        let line = split_ws(&sub(&comments, raw, &[])).iter().map(|w| st(w)).collect::<Vec<_>>().join(" ");
        let line = t_of(&line);
        if fullmatch(&target, &line).is_some() {
            labels.insert(line[..line.len() - 1].to_vec(), lines.len());
        } else if !line.is_empty() && !(line[0] == '.' || contains_prefix(&line, "glabel ") || contains_prefix(&line, "endlabel ")) {
            lines.push(line);
        }
    }
    Ok((lines, labels))
}

fn contains_prefix(t: &[char], p: &str) -> bool {
    t.len() >= p.chars().count() && t.iter().copied().zip(p.chars()).all(|(a, b)| a == b)
}

struct Mode {
    selector: Text,
    first: Text,
    count: Text,
    default: Text,
    ra: Text,
    table: Text,
}

/// `_dispatch(lines)`.
fn dispatch_mode(lines: &[Text]) -> Option<Mode> {
    if lines.is_empty() || fullmatch(&format!(r"addiu \$sp, \$sp, -{NUMBER}"), &lines[0]).is_none() {
        return None;
    }
    let joined = join_lines(&lines[1..lines.len().min(11)]);
    let m = fullmatch(
        &format!(
            r"addiu (\$a[01]), \1, -({NUMBER})\nsltiu (\$\w+), \1, ({NUMBER})\nbeqz \3, ({TARGET})\nsw \$ra, ({NUMBER})\(\$sp\)\nsll \3, \1, 2\nlui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \3\nlw \3, %lo\(\7\)\(\$at\)\njr \3\nnop"
        ),
        &joined,
    )?;
    let g = |k: usize| group(&joined, &m, k).to_vec();
    Some(Mode { selector: g(1), first: g(2), count: g(4), default: g(5), ra: g(6), table: g(7) })
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    if !(contains(asm, "sltiu") && contains(asm, "%hi(")) {
        return Ok(false);
    }
    Ok(dispatch_mode(&instructions(asm)?.0).is_some())
}

/// `_entries(data, table, count)`.
pub fn entries(data: &[char], table: &[char], count: i128) -> Option<Vec<Text>> {
    let t = st(table);
    let key = re_m(&format!(r"^\s*(?:dlabel\s+{t}|{t}:)\s*$")).search(data, 0)?;
    let rest = slice_from(data, key[1].unwrap());
    let words = re(&format!(r"(?:[ \t]*\n[ \t]*\.word[ \t]+{TARGET}[ \t]*){{{count}}}(?=\n|$)")).match_at(rest, 0)?;
    let matched = slice(rest, 0, words[1].unwrap());
    Some(re(TARGET).find_all(matched).iter().map(|m| matched[m[0].unwrap()..m[1].unwrap()].to_vec()).collect())
}

type Block = (Vec<i128>, Text, bool);

/// `_blocks(lines, labels, offsets, mode, default)`.
fn blocks(lines: &[Text], labels: &BTreeMap<Text, usize>, offsets: &[Text], mode: &Mode, default: &[char]) -> R<Option<Vec<Block>>> {
    let epilogue = lines.len() as isize - 3;
    let last_dash = lines[0].windows(2).rposition(|w| w == [' ', '-']);
    let size = int(&lines[0][last_dash.ok_or(())? + 2..])?;
    let e = epilogue.max(0) as usize;
    let tail: Vec<&Text> = lines.iter().skip(e).take(2).collect();
    let want = [t_of(&format!("lw $ra, {}($sp)", st(&mode.ra))), t_of("jr $ra")];
    if tail.len() != 2 || *tail[0] != want[0] || *tail[1] != want[1] {
        return Ok(None);
    }
    let Some(restore) = fullmatch(&format!(r"addiu \$sp, \$sp, ({NUMBER})"), lines.last().unwrap()) else { return Ok(None) };
    if int(group(lines.last().unwrap(), &restore, 1))? != size {
        return Ok(None);
    }
    let addresses: Vec<isize> = offsets.iter().map(|l| labels.get(l).map_or(-1, |v| *v as isize)).collect();
    let fallback = labels.get(default).map_or(-1, |v| *v as isize);
    let mut groups: BTreeMap<isize, Vec<i128>> = BTreeMap::new();
    let first = int(&mode.first)?;
    for (k, position) in addresses.iter().enumerate() {
        groups.entry(*position).or_default().push(first + k as i128);
    }
    if !groups.contains_key(&fallback) || *groups.keys().next().unwrap() != 11 {
        return Ok(None);
    }
    let order: Vec<isize> = groups.keys().copied().collect();
    let mut result = vec![];
    for (i, &position) in order.iter().enumerate() {
        let end = if i + 1 < order.len() { order[i + 1] } else { epilogue };
        if position < 11 || end > epilogue {
            return Ok(None);
        }
        let block: Vec<&Text> = lines.iter().skip(position as usize).take((end - position).max(0) as usize).collect();
        if !(block.len() == 2 || block.len() == 4) || *block[1] != t_of("nop") {
            return Ok(None);
        }
        let Some(call) = fullmatch(&format!(r"jal ({IDENT})"), block[0]) else { return Ok(None) };
        if block.len() == 4 {
            let Some(jump) = fullmatch(&format!(r"j ({TARGET})"), block[2]) else { return Ok(None) };
            if labels.get(group(block[2], &jump, 1)).map(|v| *v as isize) != Some(epilogue) || *block[3] != t_of("nop") {
                return Ok(None);
            }
        } else if end != epilogue {
            return Ok(None);
        }
        result.push((groups[&position].clone(), group(block[0], &call, 1).to_vec(), position == fallback));
    }
    Ok(Some(result))
}

/// `_source_groups(text, index, default=False)`.
fn source_groups(text: &[char], index: &[char], default: bool) -> R<Option<Vec<Block>>> {
    let group_re = re(&format!(r"((?:case {NUMBER}: )+)({IDENT})\(({IDENT})\);(?: (return;) ?)?"));
    let case_re = re(&format!(r"case ({NUMBER}):"));
    let (mut cursor, mut groups) = (0usize, vec![]);
    while let Some(hit) = group_re.match_at(text, cursor) {
        if group(text, &hit, 3) != index || (!default && hit[8].is_none()) {
            return Ok(None);
        }
        let labels = group(text, &hit, 1);
        let mut cases = vec![];
        for c in case_re.find_all(labels) {
            cases.push(int(group(labels, &c, 1))?);
        }
        cases.sort();
        groups.push((cases, group(text, &hit, 2).to_vec(), default));
        cursor = hit[1].unwrap();
    }
    Ok(if cursor == text.len() && !groups.is_empty() { Some(groups) } else { None })
}

/// `rewrite(source, name, asm, data, context='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], data: &[char], context: &[char]) -> R<Option<Text>> {
    if data.is_empty() || !contains(source, "switch (") || !contains(source, "} else {") || !contains(source, "case ") {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let end = rstrip(slice(&part.clean, 0, part.end)).len() as isize - 1;
    let flat = split_ws(slice(&part.clean, part.opening + 1, end.max(0) as usize)).iter().map(|w| st(w)).collect::<Vec<_>>().join(" ");
    let draft_re = format!(
        r"u32 ({IDENT}); \1 = ({IDENT}) - ({NUMBER}); if \(\1 < ({NUMBER})\) \{{ switch \(\2\) \{{ ([^{{}}]+) \}} \}} else \{{ ([^{{}}]+) \}}"
    );
    let flat = t_of(&flat);
    let Some(draft) = fullmatch(&draft_re, &flat) else { return Ok(None) };
    let d = |k: usize| group(&flat, &draft, k).to_vec();
    let (lines, labels) = instructions(asm)?;
    let Some(mode) = dispatch_mode(&lines) else { return Ok(None) };
    if int(&mode.first)? != int(&d(3))? {
        return Ok(None);
    }
    let count = int(&mode.count)?;
    if !(2 <= count && count <= 32) || int(&d(4))? != count {
        return Ok(None);
    }
    let offsets = entries(data, &mode.table, count);
    let ordinary = source_groups(&d(5), &d(1), false)?;
    let fallback = source_groups(&d(6), &d(1), true)?;
    let (Some(offsets), Some(ordinary), Some(fallback)) = (offsets, ordinary, fallback) else { return Ok(None) };
    if fallback.len() != 1 {
        return Ok(None);
    }
    let Some(found) = blocks(&lines, &labels, &offsets, &mode, &mode.default)? else { return Ok(None) };
    if found.is_empty() {
        return Ok(None);
    }
    let mut a = found.clone();
    a.sort();
    let mut b: Vec<Block> = ordinary.iter().chain(fallback.iter()).cloned().collect();
    b.sort();
    if a != b {
        return Ok(None);
    }
    let selector = d(2);
    let before = slice(&part.clean, 0, part.opening);
    let Some(signature) = re(&format!(r"\bvoid\s+{}\(s32 {}\)\s*$", esc(name), esc(&selector))).search(before, 0) else { return Ok(None) };
    let mut want = t_of("arg");
    want.push(*mode.selector.last().unwrap());
    if selector != want {
        return Ok(None);
    }
    let mut params = format!("s32 {}", st(&selector));
    if mode.selector == t_of("$a1") {
        let mut joined = part.clean.clone();
        joined.push('\n');
        joined.extend_from_slice(context);
        if re(r"\barg0\b").search(&joined, 0).is_some() {
            return Ok(None);
        }
        params = format!("s32 arg0, {params}");
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let callees: BTreeSet<&Text> = found.iter().map(|b| &b.1).collect();
    let prefix = slice(source, 0, signature[0].unwrap());
    for callee in callees {
        let c = st(callee);
        if re(&format!(r"\b{c}\b")).search(context, 0).is_some() {
            return Ok(None);
        }
        let Some(proto) = re_m(&format!(r"^M2C_UNK {c}(\(u32\));[ \t]*/\* extern \*/[ \t]*$")).search(prefix, 0) else { return Ok(None) };
        let (a, b) = span(&proto, 1);
        edits.push((a, b, t_of("()")));
    }
    let mut body = vec![format!("void {}({params}) {{", st(name)), format!("    switch ({}) {{", st(&selector))];
    for (cases, callee, is_default) in &found {
        if *is_default {
            body.push("    default:".into());
        }
        for case in cases {
            body.push(format!("    case {case}:"));
        }
        body.push(format!("        {}();", st(callee)));
        body.push("        break;".into());
    }
    body.push("    }".into());
    body.push("}".into());
    edits.push((signature[0].unwrap(), (end + 1) as usize, t_of(&body.join("\n"))));
    Ok(Some(edit(source, &edits)))
}

/// `explicit_default_labels(source, name, asm, data)`.
pub fn explicit_default_labels(source: &[char], name: &[char], asm: &[char], data: &[char]) -> R<Option<Text>> {
    if data.is_empty() || !contains(source, "u32 ") || !contains(source, "switch (") || !contains(asm, "andi") {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let masked = re_m(&format!(
        r"^([ \t]*)(u32)[ \t]+({IDENT});\s+(?:(?:{IDENT} = {IDENT};)\s+)?\3 = ({IDENT}) & ({NUMBER});\s+switch \(\3\) \{{\n([^{{}}]+)^[ \t]*\}}"
    ));
    let limit = part.end.min(part.clean.len());
    let Some(switch) = masked.search(&part.clean[..limit], part.opening + 1) else { return Ok(None) };
    let clean = &part.clean;
    let body_text = part.body();
    let temp = group(clean, &switch, 3).to_vec();
    if re(r"\bswitch\s*\(").find_all(body_text).len() != 1 || re(&format!(r"\b{}\b", esc(&temp))).find_all(body_text).len() != 3 {
        return Ok(None);
    }
    let (lines, labels) = instructions(asm)?;
    let joined = join_lines(&lines);
    let dispatch_re = format!(
        r"^andi (\$a[0-3]), \1, ({NUMBER})\nsltiu (\$\w+), \1, ({NUMBER})\nbeqz \3, ({TARGET})\n(?:nop\n)?sll \3, \1, 2\nlui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \3\nlw \3, %lo\(\6\)\(\$at\)\njr \3\nnop(?:\n|$)"
    );
    let Some(dispatch) = re(&dispatch_re).match_at(&joined, 0) else { return Ok(None) };
    let dg = |k: usize| group(&joined, &dispatch, k).to_vec();
    let mask = int(&dg(2))?;
    if mask != 255 && mask != 65535 {
        return Ok(None);
    }
    let mut want = t_of("arg");
    want.push(*dg(1).last().unwrap());
    if mask != int(group(clean, &switch, 5))? || group(clean, &switch, 4) != want {
        return Ok(None);
    }
    let count = int(&dg(4))?;
    if !(2 <= count && count <= 32) {
        return Ok(None);
    }
    let targets = entries(data, &dg(6), count);
    let fallback = labels.get(&dg(5)).copied();
    let (Some(targets), Some(fallback)) = (targets, fallback) else { return Ok(None) };
    if targets.is_empty() || targets.iter().any(|t| !labels.contains_key(t)) {
        return Ok(None);
    }
    let body = group(clean, &switch, 6);
    let case_re = re_m(&format!(r"^([ \t]*)(?:case ({NUMBER})|(default)):[ \t]*$"));
    let cases: Vec<Vec<Option<usize>>> = case_re.find_all(body);
    let mut values: Vec<i128> = vec![];
    for c in &cases {
        if c[4].is_some() {
            values.push(int(group(body, c, 2))?);
        }
    }
    if values.is_empty() || values[0] < 1 {
        return Ok(None);
    }
    let expected: Vec<i128> = (values[0]..count).collect();
    if values != expected {
        return Ok(None);
    }
    for (number, target) in targets.iter().enumerate() {
        if (labels[target] == fallback) != ((number as i128) < values[0]) {
            return Ok(None);
        }
    }
    let distinct: BTreeSet<usize> = targets.iter().skip(values[0] as usize).map(|t| labels[t]).collect();
    if distinct.len() != values.len() {
        return Ok(None);
    }
    let defaults: Vec<usize> = cases.iter().enumerate().filter(|(_, c)| c[6].is_some()).map(|(i, _)| i).collect();
    if !defaults.is_empty() && (defaults.len() != 1 || defaults[0] != cases.len() - 1) {
        return Ok(None);
    }
    let tail_re = re(r"\b(?:break|return(?:\s+[^;]+)?)\s*;\s*$");
    for (index, case) in cases.iter().enumerate() {
        let stop = if index + 1 < cases.len() { cases[index + 1][0].unwrap() } else { body.len() };
        if tail_re.search(slice(body, case[1].unwrap(), stop), 0).is_none() {
            return Ok(None);
        }
    }
    let where_ = if let Some(&d) = defaults.first() { &cases[d] } else { &cases[0] };
    let indent = st(group(body, where_, 1));
    let mut added = String::new();
    for number in 0..values[0] {
        added.push_str(&format!("{indent}case {number}:\n"));
    }
    if defaults.is_empty() {
        added.push_str(&format!("{indent}    break;\n"));
    }
    let at = switch[12].unwrap() + where_[0].unwrap();
    let (ta, tb) = span(&switch, 2);
    Ok(Some(edit(source, &[(at, at, t_of(&added)), (ta, tb, t_of("s32"))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt = |r: R<Option<Text>>| match r {
        Err(()) => "ni".to_string(),
        Ok(None) => "none".to_string(),
        Ok(Some(t)) => s(&t),
    };
    match name {
        "shared_default_drafts.applies" => Some(match applies(&text(a[0])) {
            Ok(v) => b(v),
            Err(()) => "ni".into(),
        }),
        "shared_default_drafts.rewrite" => Some(opt(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])))),
        "shared_default_drafts.explicit_default_labels" => Some(opt(explicit_default_labels(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])))),
        _ => None,
    }
}
