//! measured_cursor_schedule.py: measured MIPS differences used to recover cursor and call operand ordering. Public:
//! [`variants`] (`asm` defaults to empty). `None` (answered `ni`): `normalized_integer_lines`/`shared_default_drafts::
//! instructions` hand over (a non-ASCII digit), or a literal does not fit 128 bits; the Python answers those.
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, py_int, re, slice, Edit};
use super::shared_default_drafts::instructions;
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = (Text, Text, Text);

const RECORD: &str = "andi $a1, $a1, 65535\nsll $v0, $a1, 2\nlw $v1, 16($a0)\naddu $v0, $v0, $a1\nsll $v0, $v0, 2\naddu $t1, $v1, $v0\nlbu $v0, 15($t1)\nlw $a1, 4($t1)\nbeqz $v0, @25\naddu $t0, $zero, $zero\naddiu $a0, $a1, 8\nlw $v0, 0($a1)\nbnel $v0, $a2, @19\naddiu $t0, $t0, 1\nlb $v0, -4($a0)\nbnel $v0, $zero, @19\naddiu $t0, $t0, 1\nj @25\nsw $a3, 0($a0)\naddiu $a0, $a0, 12\nlbu $v1, 15($t1)\nandi $v0, $t0, 65535\nsltu $v0, $v0, $v1\nbnez $v0, @11\naddiu $a1, $a1, 12\njr $ra\nnop";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}

fn full(p: &str) -> Regex {
    rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0)
}

fn pat(p: &str) -> String {
    p.replace("<IDENT>", IDENT).replace("<NUMBER>", NUMBER)
}

fn named<'a>(r: &Regex, t: &'a [char], m: &Caps, name: &str) -> Option<&'a [char]> {
    let k = *r.names.get(name)?;
    match (m.get(2 * k).copied().flatten(), m.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn nspan(r: &Regex, m: &Caps, name: &str) -> (usize, usize) {
    let k = r.names[name];
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

fn words(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn contains(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

/// `_moved(rows, changed)`: `(text, before)` of an instruction that moved between two `o` rows.
fn moved(rows: &[Row], changed: &[usize]) -> Option<(Text, bool)> {
    let (earlier, later) = (&rows[changed[0]], &rows[changed[1]]);
    if earlier.0 != cs("o") || later.0 != cs("o") {
        return None;
    }
    if !earlier.1.is_empty() && earlier.1 == later.2 && earlier.2.is_empty() && later.1.is_empty() {
        return Some((earlier.1.clone(), true));
    }
    if !earlier.2.is_empty() && earlier.2 == later.1 && earlier.1.is_empty() && later.2.is_empty() {
        return Some((earlier.2.clone(), false));
    }
    None
}

fn find_nl(t: &[char], from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == '\n')
}

/// `_call_clamp`.
fn call_clamp(part: &View, rows: &[Row], changed: &[usize], end: usize) -> Option<Option<Text>> {
    let (first, last) = (changed[0], changed[1]);
    if first < 2 || last + 4 >= rows.len() || last - first != 4 {
        return Some(None);
    }
    let Some(mv) = moved(rows, changed) else { return Some(None) };
    if mv.1 || fm(&pat(r"addiu \$a0, \$sp, <NUMBER>"), &mv.0).is_none() {
        return Some(None);
    }
    let lines: Vec<Text> = rows[first + 1..last].iter().map(|r| r.1.clone()).collect();
    let ops = normalized_integer_lines(&lines)?;
    let want = ["nor $v1, $zero, $v0", "sra $v1, $v1, 31", "and $v0, $v0, $v1"];
    if ops.len() != 3 || ops.iter().zip(want).any(|(o, w)| *o != cs(w)) {
        return Some(None);
    }
    let before = fm(&pat(r"jal (<IDENT>)"), &rows[first - 2].1);
    let symbol = fm(&pat(r"lui \$a1, %hi\((<IDENT>)\)"), &rows[last + 1].1);
    let after = fm(&pat(r"jal (<IDENT>)"), &rows[last + 3].1);
    let (Some(before), Some(symbol), Some(after)) = (before, symbol, after) else { return Some(None) };
    let before = group(&rows[first - 2].1, &before, 1).to_vec();
    let symbol = group(&rows[last + 1].1, &symbol, 1).to_vec();
    let after = group(&rows[last + 3].1, &after, 1).to_vec();
    if rows[first - 1].1 != cs("nop")
        || rows[last + 2].1 != cs(&format!("addiu $a1, $a1, %lo({})", st(&symbol)))
        || rows[last + 4].1 != cs("andi $a2, $v0, 0xffff")
    {
        return Some(None);
    }
    let shape_rx = rx(
        &[&cs(&pat(&format!(
            r"(?m)^(?P<indent>[ \t]*)(?P<value><IDENT>)\s*=\s*{}\([^;]*\);\n(?P=indent){}\(&(?P<buffer><IDENT>(?:\.<IDENT>)*), &{}, (?P<expression>(?P=value) & \(\(s32\) ~(?P=value) >> (?:31|0x1F)\)) & 0xFFFF\);",
            st(&before),
            st(&after),
            st(&symbol)
        )))],
        0,
    );
    let hay = &part.clean[..end];
    let Some(hit) = shape_rx.search(hay, part.opening + 1) else { return Some(None) };
    let value = named(&shape_rx, hay, &hit, "value").unwrap().to_vec();
    let vs = e(&value);
    if re(&format!(r"\bs32\s+{vs}\s*;")).search(part.body(), 0).is_none() {
        return Some(None);
    }
    if re(&format!(r"(?&)\s*{vs}\b")).search(part.body(), 0).is_some() || re(&format!(r"\b{vs}\b")).search(&part.clean[hit[1].unwrap()..end], 0).is_some() {
        return Some(None);
    }
    let call_start = find_nl(&part.clean, hit[0].unwrap())? + 1;
    let indent = named(&shape_rx, hay, &hit, "indent").unwrap();
    let v = st(&value);
    let assignment = format!("{}{v} &= (s32) ~{v} >> 31;\n", st(indent));
    let (xs, xe) = nspan(&shape_rx, &hit, "expression");
    let edits: Vec<Edit> = vec![(call_start, call_start, cs(&assignment)), (xs, xe, value)];
    Some(Some(edit(&part.source, &edits)))
}

/// `_context_reload`.
fn context_reload(part: &View, rows: &[Row], changed: &[usize], end: usize) -> Option<Option<Text>> {
    let (first, last) = (changed[0], changed[1]);
    if first < 4 || last + 5 >= rows.len() || last - first != 3 {
        return Some(None);
    }
    let Some(mv) = moved(rows, changed) else { return Some(None) };
    if !mv.1 {
        return Some(None);
    }
    let old_call = fm(&pat(r"jal (<IDENT>)"), &rows[first - 4].1);
    let global_load = fm(&pat(r"lw \$a0, %lo\((<IDENT>)\)\(\$a0\)"), &rows[first - 1].1);
    let store = fm(&pat(r"sw \$s0, (<NUMBER>)\(\$a0\)"), &mv.0);
    let new_call = fm(&pat(r"jal (<IDENT>)"), &rows[last + 4].1);
    let (Some(old_call), Some(global_load), Some(store), Some(new_call)) = (old_call, global_load, store, new_call) else { return Some(None) };
    if rows[first - 3].1 != cs("move $s0, $a0") {
        return Some(None);
    }
    let old_call = group(&rows[first - 4].1, &old_call, 1).to_vec();
    let symbol = group(&rows[first - 1].1, &global_load, 1).to_vec();
    let store_n = group(&mv.0, &store, 1).to_vec();
    let new_call = group(&rows[last + 4].1, &new_call, 1).to_vec();
    let offset = integer(&store_n)?;
    if rows[first - 2].1 != cs(&format!("lui $a0, %hi({})", st(&symbol))) || rows[first + 1].1 != cs(&format!("lw $a1, {}($a0)", st(&store_n))) {
        return Some(None);
    }
    let checks = [(first + 2, "addiu $v1, $zero, 1"), (last + 1, "sh $v1, ($a0)"), (last + 2, "lw $v1, 4($a1)"), (last + 3, "sw $v1, 0xc($a0)"), (last + 5, "move $a0, $v0")];
    if checks.iter().any(|&(i, w)| rows[i].1 != cs(w)) {
        return Some(None);
    }
    let sym = st(&symbol);
    let record = format!(r"\(\((?P<type><IDENT>)\*\){sym}\)->");
    let same = format!(r"\(\((?P=type)\*\){sym}\)->");
    let hex = format!("{:X}", offset);
    let shape_rx = rx(
        &[&cs(&pat(&format!(
            r"(?m)^[ \t]*(?P<status><IDENT>) = {}\(\);\n(?P<load>[ \t]*(?P<local><IDENT>) = {record}field_{hex};\n)[ \t]*{same}field_{hex} = (?P<mode><IDENT>);\n(?P<flag>[ \t]*{same}field_0 = 1;\n)[ \t]*{same}field_C = \(s32\) M2C_FIELD\((?P=local), s32 \*, 4\);\n[ \t]*{}\((?P=status), (?P=local)\);",
            st(&old_call),
            st(&new_call)
        )))],
        0,
    );
    let hay = &part.clean[..end];
    let Some(hit) = shape_rx.search(hay, part.opening + 1) else { return Some(None) };
    let local = named(&shape_rx, hay, &hit, "local").unwrap();
    if re(&format!(r"\b{}\b", e(local))).find_all(part.body()).len() != 4 {
        return Some(None);
    }
    let (ls, le) = nspan(&shape_rx, &hit, "load");
    let fe = nspan(&shape_rx, &hit, "flag").1;
    let load = part.clean[ls..le].to_vec();
    Some(Some(edit(&part.source, &[(ls, le, vec![]), (fe, fe, load)])))
}

/// `_trace(asm, size)`.
fn trace(asm: &[char], size: usize) -> Option<Text> {
    let (lines, labels) = instructions(asm).ok()?;
    if lines.len() != size {
        return Some(vec![]);
    }
    let mut result: Vec<Text> = vec![];
    for line in normalized_integer_lines(&lines)? {
        let mut line = line;
        let branch = ["beqz ", "bne ", "bnez ", "bnel ", "j "].iter().any(|p| line.starts_with(&cs(p)));
        if branch {
            let label: Text = line.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last().unwrap_or(&[]).to_vec();
            let Some(&at) = labels.get(&label) else { return Some(vec![]) };
            line.truncate(line.len() - label.len());
            line.extend(cs(&format!("@{at}")));
        }
        result.push(line);
    }
    Some(result.join(&['\n'][..]))
}

fn list_rx() -> Regex {
    full(&pat(
        r"lui \$v0, %hi\((?P<sym>\w+) \+ (?P<global>\d+)\)
lw \$v0, %lo\((?P=sym) \+ (?P=global)\)\(\$v0\)
lw \$v0, (?P<head>\d+)\(\$v0\)
lw \$v1, 0\(\$v0\)
beqz \$v1, @17
addu \$a1, \$zero, \$zero
andi \$a0, \$a0, 255
andi \$v0, \$a1, 255
bne \$v0, \$a0, @14
nop
lw \$v0, (?P<flags>\d+)\(\$v1\)
ori \$v0, \$v0, (?P<bit>\d+)
j @17
sw \$v0, (?P=flags)\(\$v1\)
lw \$v1, (?P<next>\d+)\(\$v1\)
bnez \$v1, @7
addiu \$a1, \$a1, 1
jr \$ra
nop",
    ))
}

/// `_masked_list`.
fn masked_list(part: &View, name: &[char], rows: &[Row], asm: &[char], end: usize) -> Option<Option<Text>> {
    if !rows.iter().any(|(m, t, _)| *m == cs("i") && t.starts_with(&cs("bnez "))) {
        return Some(None);
    }
    let tr = trace(asm, 19)?;
    let lr = list_rx();
    let target = lr.match_at(&tr, 0);
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&pat(&format!(r"\bvoid\s+{}\(s32 (<IDENT>)\)\s*$", e(name))));
    let sig = sig_re.search(head, 0);
    let (Some(target), Some(sig)) = (target, sig) else { return Some(None) };
    let incoming = group(head, &sig, 1).to_vec();
    let tg = |k: &str| named(&lr, &tr, &target, k).unwrap().to_vec();
    let body0 = slice(&part.clean, part.opening + 1, end - 1).to_vec();
    let sub_re = re(&pat(
        r"(?P<label>__repair_rows):\s*\{\s*do\s*\{\s*do\s*\{\s*(<IDENT>)\s*\+= 1;\s*\} while \(0\);\s*\} while \(0\);\s*\}\s*if \(0\) goto (?P=label);",
    ));
    let mut body: Text = vec![];
    let mut last = 0;
    for m in sub_re.find_all(&body0) {
        body.extend_from_slice(&body0[last..m[0].unwrap()]);
        body.extend_from_slice(group(&body0, &m, 2));
        body.extend(cs(" += 1;"));
        last = m[1].unwrap();
    }
    body.extend_from_slice(&body0[last..]);
    let sym = st(&tg("sym"));
    let inc = st(&incoming);
    let prefix = full(&pat(&format!(
        r"s32 (?P<i><IDENT>); void \*(?P<node><IDENT>); (?P=node) = \*M2C_FIELD\(M2C_FIELD\(&{sym}, void \*\*, (?P<global><NUMBER>)\), void \*\*\*, (?P<head><NUMBER>)\); (?P=i) = 0; if \((?P=node) != NULL\) \{{ (?P<label><IDENT>): if \(\(\s*(?P=i) & 0xFF\) == \({inc} & 0xFF\)\) \{{ M2C_FIELD\((?P=node), s32 \*, (?P<flags><NUMBER>)\) = \(s32\) \(M2C_FIELD\((?P=node), s32 \*, (?P=flags)\) \| (?P<bit><NUMBER>)\); return; \}} (?P=node) = M2C_FIELD\((?P=node), void \*\*, (?P<next><NUMBER>)\); (?P=i) \+= 1; (?:if \((?P=node) == NULL\) \{{ \}} else \{{|if \((?P=node) != NULL\) \{{) goto (?P=label); \}} \}}"
    )));
    let text = words(&body);
    let Some(found) = prefix.match_at(&text, 0) else { return Some(None) };
    let fd = |k: &str| named(&prefix, &text, &found, k).unwrap().to_vec();
    for k in ["global", "head", "flags", "next", "bit"] {
        let (a, b) = (integer(&fd(k))?, py_int(&tg(k), 10)?);
        if a != b {
            return Some(None);
        }
    }
    let (i, node, dest) = (st(&fd("i")), st(&fd("node")), st(&fd("label")));
    let (g, h, fl, bit, nx) = (st(&fd("global")), st(&fd("head")), st(&fd("flags")), st(&fd("bit")), st(&fd("next")));
    let rewritten = format!(
        "\n    s32 __repair_cursor_key;\n    s32 {i};\n    void *{node};\n    {node} = *M2C_FIELD(M2C_FIELD(&{sym}, void **, {g}), void ***, {h});\n    {i} = 0;\n    if ({node} != NULL) {{\n        __repair_cursor_key = {inc} & 0xFF;\n{dest}:\n        if (({i} & 0xFF) == __repair_cursor_key) {{\n            M2C_FIELD({node}, s32 *, {fl}) = (s32) (M2C_FIELD({node}, s32 *, {fl}) | {bit});\n            return;\n        }}\n        {node} = M2C_FIELD({node}, void **, {nx});\n        {i} += 1;\n        if ({node} != NULL) {{\n            goto {dest};\n        }}\n    }}\n"
    );
    Some(Some(edit(&part.source, &[(part.opening + 1, end - 1, cs(&rewritten))])))
}

fn record_source() -> Regex {
    shape(
        "char *@rec; s32 @index; void *@entry; void *@value; @entry = M2C_FIELD(@base, s32 *, 0x10) + ((@page & 0xFFFF) * 0x14); @rec = M2C_FIELD(@entry, s32 **, 4); @index = 0; if (M2C_FIELD(@entry, u8 *, 0xF) != 0) { @value = (void *)(@rec); @value = (void *)((char *)@value + (s32)(8)); @loop: if (*(s32 *)@rec != @key) { @index += 1; goto @advance; } if (M2C_FIELD(@value, s8 *, -4) == 0) { M2C_FIELD(@value, s32 *, 0) = @new; } else { @index += 1; @advance: @rec += 0xC; @value += 0xC; if ((u32) (@index & 0xFFFF) >= (u8) M2C_FIELD(@entry, u8 *, 0xF)) { } else { goto @loop; } } }",
        &[],
    )
}

/// `_record_cursor`.
fn record_cursor(part: &View, name: &[char], rows: &[Row], asm: &[char], end: usize) -> Option<Option<Text>> {
    if rows.iter().any(|(m, _, _)| *m != cs(" ") && *m != cs("r")) {
        return Some(None);
    }
    if trace(asm, 27)? != cs(RECORD) {
        return Some(None);
    }
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&pat(&format!(
        r"\bvoid\s+{}\(void \*(<IDENT>), s32 (<IDENT>), s32 (<IDENT>), s32 (<IDENT>)\)\s*$",
        e(name)
    )));
    let Some(sig) = sig_re.search(head, 0) else { return Some(None) };
    let rs = record_source();
    let text = words(slice(&part.clean, part.opening + 1, end - 1));
    let Some(draft) = rs.match_at(&text, 0) else { return Some(None) };
    for (k, role) in ["base", "page", "key", "new"].iter().enumerate() {
        if named(&rs, &text, &draft, role).unwrap() != group(head, &sig, k + 1) {
            return Some(None);
        }
    }
    let (base, page, key, new) = (st(group(head, &sig, 1)), st(group(head, &sig, 2)), st(group(head, &sig, 3)), st(group(head, &sig, 4)));
    let body = format!(
        "\n    s8 *__repair_cursor_entry;\n    s8 *__repair_cursor_record;\n    s8 *__repair_cursor_value;\n    s32 __repair_cursor_index;\n    s32 __repair_cursor_key = {key};\n    __repair_cursor_entry = (s8 *)(*((s32 *)((char *){base} + 0x10)) + (({page} & 65535) * 20));\n    __repair_cursor_record = *((s8 **)((char *)__repair_cursor_entry + 4));\n    __repair_cursor_index = 0;\n    if ((*(u8 *)(__repair_cursor_entry + 15)) == 0) goto __repair_cursor_done;\n    __repair_cursor_value = __repair_cursor_record + 8;\n__repair_cursor_scan:\n    if (*(s32 *)__repair_cursor_record == __repair_cursor_key) goto __repair_cursor_check;\n    __repair_cursor_index += 1;\n    goto __repair_cursor_advance;\n__repair_cursor_check:\n    if ((*(s8 *)(__repair_cursor_value - 4)) == 0) goto __repair_cursor_write;\n    __repair_cursor_index += 1;\n    goto __repair_cursor_advance;\n__repair_cursor_write:\n    *(s32 *)__repair_cursor_value = {new};\n    return;\n__repair_cursor_advance:\n    __repair_cursor_value += 12;\n    __repair_cursor_record += 12;\n    if ((u32)(__repair_cursor_index & 65535) < (u8)(*(u8 *)(__repair_cursor_entry + 15))) goto __repair_cursor_scan;\n__repair_cursor_done:\n    return;\n"
    );
    Some(Some(edit(&part.source, &[(part.opening + 1, end - 1, cs(&body))])))
}

/// `variants(source, name, header, rows, asm='')`; `rows` are `(mark, expected, actual)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != cs(" ")).map(|(i, _)| i).collect();
    if changed.is_empty() || changed.len() > 9 {
        return Some(vec![]);
    }
    let part = view(source, name);
    let end = part.as_ref().and_then(|p| close(&p.clean, p.opening, '{', '}'));
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let (Some(part), Some(end)) = (part, end) else { return Some(vec![]) };
    if contains(&both, "__repair_cursor_") {
        return Some(vec![]);
    }
    if changed.len() == 2 {
        if let Some(c) = call_clamp(&part, rows, &changed, end)? {
            return Some(vec![("staged_call_clamp".to_string(), c)]);
        }
        if let Some(c) = context_reload(&part, rows, &changed, end)? {
            return Some(vec![("context_slot_reload".to_string(), c)]);
        }
    } else if changed.len() == 9 {
        if let Some(c) = masked_list(&part, name, rows, asm, end)? {
            return Some(vec![("masked_list_cursor".to_string(), c)]);
        }
        if let Some(c) = record_cursor(&part, name, rows, asm, end)? {
            return Some(vec![("paired_record_cursor".to_string(), c)]);
        }
    }
    let _ = (finditer, Caps::new());
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_cursor_schedule.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let asm = a.get(4).map_or(vec![], |c| text(c));
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &asm) {
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
