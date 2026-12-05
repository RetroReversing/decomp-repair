//! measured_kmc_lifetimes.py: measured KMC register lifetimes turned into local C edits. Public: [`variants`].
//! `None` from it: `mips::normalized_integer_lines` hands over (a non-ASCII hex digit), or a literal `integer`/`int`
//! rejects or that does not fit 128 bits; the Python answers those.
use super::integer_repair_support::{edit, integer, locals_for, refs, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, py_int, re, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const COUNTER_WRITES: &str = "lw $v0, 96($t0)\nsw $a2, 376($v0)\nlw $v0, 96($t0)\njr $ra\nsw $a3, 372($v0)";
const SLOT_MASK: &str = "xori $v0, $a1, 6\nsltu $v0, $zero, $v0\nnegu $v0, $v0\nand $a1, $a1, $v0\nsltiu $v0, $a1, 4";
const MODE: &str = "M2C_FIELD(M2C_FIELD(&@state, void **, @stateoffset), u16 *, @modeoffset)";
const FLAGS: &str = "M2C_FIELD(M2C_FIELD(&@state, void **, @stateoffset), u16 *, @flagoffset)";
const KIND: &str = "M2C_FIELD(@object, s32 *, @kindoffset)";
const SHIFT: &str = "@slot = @masked * 2";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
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

/// `_shape(template, numbers=())` without the closing `\Z` (the Python returns a plain pattern; `fullmatch` or `match`
/// is the caller's).
fn shape_open(template: &str, numbers: &[&str], fullmatch: bool) -> Regex {
    let text: String = template.split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut seen: Vec<String> = vec![];
    let (mut i, mut lit): (usize, Vec<char>) = (0, vec![]);
    while i < chars.len() {
        if chars[i] == '@' && i + 1 < chars.len() && chars[i + 1].is_ascii_lowercase() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_lowercase() {
                j += 1;
            }
            out.push_str(&e(&lit));
            lit.clear();
            let key: String = chars[i + 1..j].iter().collect();
            let token = if numbers.contains(&key.as_str()) { NUMBER } else { IDENT };
            if seen.contains(&key) {
                out.push_str(&format!("(?P={key})"));
            } else {
                out.push_str(&format!("(?P<{key}>{token})"));
                seen.push(key);
            }
            i = j;
        } else {
            lit.push(chars[i]);
            i += 1;
        }
    }
    out.push_str(&e(&lit));
    if fullmatch {
        return full(&out);
    }
    rx(&[&cs(&out)], 0)
}

fn counter_source() -> Regex {
    shape_open(
        "s32 @sum; s32 @second; s32 @first; s32 @a; s32 @b; s32 @updatedsecond; s32 @updatedfirst; void *@input; void *@state; @input = M2C_FIELD(@object, void **, 0x54); @state = M2C_FIELD(@object, void **, 0x60); @second = M2C_FIELD(@state, s32 *, 0x178); @first = M2C_FIELD(@state, s32 *, 0x174); @sum = M2C_FIELD(@input, s32 *, 0x10) + M2C_FIELD(@input, s32 *, 0x14); if (@sum >= 0x5DD) { @updatedfirst = @first + (@first < 0xFA); @a = M2C_FIELD(@output, u8 *, 4) - @updatedfirst; M2C_FIELD(@output, u8 *, 4) = (u8) (@a & ((s32) ~@a >> 0x1F)); } else { @updatedfirst = @first - (@first >= 6); } if (@sum < -0x5DC) { @updatedsecond = @second + (@second < 0xFA); @b = M2C_FIELD(@output, u8 *, 5) - @updatedsecond; M2C_FIELD(@output, u8 *, 5) = (u8) (@b & ((s32) ~@b >> 0x1F)); } else { @updatedsecond = @second - (@second >= 6); } M2C_FIELD(M2C_FIELD(@object, void **, 0x60), s32 *, 0x178) = @updatedsecond; M2C_FIELD(M2C_FIELD(@object, void **, 0x60), s32 *, 0x174) = @updatedfirst;",
        &[],
        true,
    )
}

fn slot_source() -> Regex {
    let t = format!(
        "s32 @slot; s32 @offset; u16 @mode; u32 @masked; @slot = *M2C_FIELD(M2C_FIELD(&@owner, void **, @owneroffset), s32 **, @ownerfield); @masked = @slot & -(@slot != 6); if ((@masked < 4U) && ((({MODE} == 2) && !({FLAGS} & 1) && ({SHIFT}, ({KIND} == 3))) || ((@mode = {MODE}, (@mode == {KIND})) && ({FLAGS} & 1) && ({SHIFT}, (@mode == 2))) || ((@mode = {MODE}, (@mode == 1)) && ({SHIFT}, ({KIND} == @mode))))) {{ @offset = (@slot + @masked) * 4;"
    );
    shape_open(&t, &["stateoffset", "modeoffset", "flagoffset", "kindoffset", "owneroffset", "ownerfield"], false)
}

fn call_result() -> Regex {
    rx(
        &[&cs(&pat(
            r"jal (?P<call><IDENT>)\n[^\n]+\nlw \$v1, [^\n]+\nandi \$v0, \$v0, 65535\nsll \$a0, \$v0, \d+\n(?:(?:(?:addu|addiu|andi|lui|lw|or|sll) (?!\$v0,)|(?:sb|sh|sw) )[^\n]+\n){1,80}lw \$ra, \d+\(\$sp\)\n(?:lw \$s[0-7], \d+\(\$sp\)\n){0,8}jr \$ra\naddiu \$sp, \$sp, \d+$",
        ))],
        0,
    )
}

fn walk() -> Regex {
    rx(
        &[&cs(&pat(
            r"lh \$v0, (?P<bound>\d*)\(\$s2\)\nblez \$v0, (?P<done>\d+)\nmove \$s1, \$zero\nmove \$s0, \$s2\nlw \$v0, (?P<field>\d+)\(\$s0\)\naddu \$a0, \$v0, \$s3\nbeqz \$a0, (?P<resume>\d+)\nsw \$a0, (?P=field)\(\$s0\)\nmove \$a1, \$s3\njal (?P<call><IDENT>)\nmove \$a2, \$s4\nlh \$v0, (?P=bound)\(\$s2\)\naddiu \$s1, \$s1, 1\nslt \$v0, \$s1, \$v0\nbnez \$v0, (?P<back>\d+)\naddiu \$s0, \$s0, (?P<stride>\d+)\nlw \$ra, \d+\(\$sp\)",
        ))],
        0,
    )
}

fn walk_source() -> Regex {
    rx(
        &[&cs(&pat(
            r"(?P<count><IDENT>)\s*=\s*0;\s*(?:(?P<zero><IDENT>)\s*=\s*0;\s*)?if\s*\(M2C_FIELD\((?P<base><IDENT>),\s*s16\s*\*,\s*(?P<bound><NUMBER>)\)\s*>\s*(?(zero)(?P=zero)|0)\)\s*\{(?P<loop>\s*(?P<cursor><IDENT>)\s*=\s*(?P=base);\s*(?P<label><IDENT>)\s*:\s*\{\s*(?P<value><IDENT>)\s*=\s*M2C_FIELD\((?P=cursor),\s*s32\s*\*,\s*(?P<field><NUMBER>)\)\s*\+\s*(?P<bias><IDENT>);\s*M2C_FIELD\((?P=cursor),\s*s32\s*\*,\s*(?P=field)\)\s*=\s*(?P=value);\s*if\s*\(\s*(?P=value)\s*!=\s*0\s*\)\s*\{\s*(?P<call><IDENT>)\(\s*(?P=value),\s*(?P=bias),\s*(?P<extra><IDENT>)\s*\);\s*\}\s*(?P=count)\s*\+=\s*1;\s*(?P=cursor)\s*\+=\s*(?P<stride><NUMBER>);\s*\}\s*if\s*\((?P=count)\s*<\s*M2C_FIELD\((?P=base),\s*s16\s*\*,\s*(?P=bound)\)\)\s*goto\s+(?P=label);)\s*\}",
        ))],
        0,
    )
}

fn slot_table() -> Regex {
    rx(
        &[&cs(&pat(
            r"sll \$v0, \$a1, 1\nlw \$v1, (?P<first>\d+)\(\$a0\)\naddu \$v0, \$v0, \$a1\nsll \$v0, \$v0, 2\nlui \$at, %hi\((?P<a><IDENT>)\)\naddu \$at, \$at, \$v0\nsw \$v1, %lo\((?P=a)\)\(\$at\)\nlw \$v1, (?P<second>\d+)\(\$a0\)\nlui \$at, %hi\((?P<b><IDENT>)\)\naddu \$at, \$at, \$v0\nsw \$v1, %lo\((?P=b)\)\(\$at\)\nlw \$v1, (?P<third>\d+)\(\$a0\)\nlui \$at, %hi\((?P<c><IDENT>)\)\naddu \$at, \$at, \$v0\nsw \$v1, %lo\((?P=c)\)\(\$at\)\njr \$ra\nnop$",
        ))],
        0,
    )
}

fn int10(t: &[char]) -> Option<i128> {
    py_int(t, 10)
}

fn name_re(name: &[char], tail: &str) -> Regex {
    re(&format!(r"\bvoid\s+{}\({tail}", e(name)))
}

/// `_return_result(part, name, header, rows, callee)`.
fn return_result(part: &View, name: &[char], header: &[char], rows: &[(Text, Text, Text)], callee: &[char]) -> Option<Option<Text>> {
    let evidence = rx(&[&cs(r"andi \$(?!v0\b)\w+, \$v0, (?:0xffff|65535)$")], IGNORECASE);
    let has = rows.iter().any(|(mark, left, right)| {
        *mark != cs(" ") && evidence.match_at(right, 0).is_some() && (*left == cs("andi $v0, $v0, 0xffff") || *left == cs("andi $v0, $v0, 65535"))
    });
    if !has {
        return Some(None);
    }
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\bvoid(?=\s+{}\s*\([^()]*\)\s*$)", e(name))).search(head, 0) else { return Some(None) };
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(&head[..sig[0].unwrap()]);
    ctx.push('\n');
    ctx.extend_from_slice(slice(&part.clean, part.end, part.clean.len()));
    if re(&format!(r"\b{}\s*\(", e(name))).search(&ctx, 0).is_some() {
        return Some(None);
    }
    let body = part.body();
    if re(r"\b(?:return|goto)\b").search(body, 0).is_some() {
        return Some(None);
    }
    let a_re = re(&pat(&format!(r"\b(?P<value><IDENT>)\s*=\s*(?P<call>{}\([^()]*\))\s*&\s*(?P<mask><NUMBER>);", st(callee))));
    let Some(a) = a_re.search(body, 0) else { return Some(None) };
    let mask = integer(named(&a_re, body, &a, "mask").unwrap())?;
    if mask != 65535 {
        return Some(None);
    }
    let value = named(&a_re, body, &a, "value").unwrap().to_vec();
    let body_start = part.opening + 1;
    let assign_start = body_start + a[0].unwrap();
    let prefix = slice(&part.clean, body_start, assign_start);
    let opens = prefix.iter().filter(|&&c| c == '{').count();
    let closes = prefix.iter().filter(|&&c| c == '}').count();
    let last = super::pattern_repairs::rstrip(prefix).last().copied();
    if opens != closes || !matches!(last, Some(';') | Some('}')) {
        return Some(None);
    }
    let decl = locals_for(part).into_iter().find(|d| d.name(part) == value.as_slice() && d.type_(part) == cs("s32").as_slice());
    let Some(decl) = decl else { return Some(None) };
    if slice(&part.clean, part.opening + 1, decl.start).contains(&'{') {
        return Some(None);
    }
    let after = re(r"\s*(?:(?:[+*/%&|^-]|<<|>>)?=(?!=)|\+\+|--)");
    let before = re(r"(?:\+\+|--)\s*$");
    for (us, ue) in refs(part, &decl) {
        if us == assign_start {
            continue;
        }
        if after.match_at(&part.clean[ue..], 0).is_some() || before.search(&part.clean[..us], 0).is_some() {
            return Some(None);
        }
    }
    let (cs_, ce) = nspan(&a_re, &a, "call");
    let call_start = body_start + cs_;
    let call = &part.source[call_start..body_start + ce];
    let mask_end = body_start + nspan(&a_re, &a, "mask").1;
    let mut rep = cs("(u16)");
    rep.extend_from_slice(call);
    let edits: Vec<Edit> = vec![
        (sig[0].unwrap(), sig[1].unwrap(), cs("s32")),
        (call_start, mask_end, rep),
        (part.end - 1, part.end - 1, cs(&format!("    return {};\n", st(&value)))),
    ];
    Some(Some(edit(&part.source, &edits)))
}

/// `_guarded_walk(part, name, target, trace)`.
fn guarded_walk(part: &View, name: &[char], wr: &Regex, target: &Caps, trace: &[char]) -> Option<Option<Text>> {
    let wsrc = walk_source();
    let hay = &part.clean[..part.end - 1];
    let Some(m) = wsrc.search(hay, part.opening + 1) else { return Some(None) };
    let tg = |n: &str| named(wr, trace, target, n).unwrap().to_vec();
    for key in ["bound", "field", "stride"] {
        let a = integer(named(&wsrc, hay, &m, key).unwrap())?;
        let t = tg(key);
        let b = if t.is_empty() { 0 } else { int10(&t)? };
        if a != b {
            return Some(None);
        }
    }
    let head = slice(&part.clean, 0, part.opening);
    let args_re = re(&pat(&format!(
        r"\bvoid\s+{}\(\s*void\s*\*\s*(<IDENT>),\s*s32\s+(<IDENT>),\s*(?:s32|M2C_UNK)\s+(<IDENT>)\s*\)\s*$",
        e(name)
    )));
    let Some(args) = args_re.search(head, 0) else { return Some(None) };
    for (k, key) in ["base", "bias", "extra"].iter().enumerate() {
        if group(head, &args, k + 1) != named(&wsrc, hay, &m, key).unwrap() {
            return Some(None);
        }
    }
    let keys = ["base", "bias", "extra", "cursor", "label", "value", "count", "zero", "call"];
    let roles: Vec<Text> = keys.iter().filter_map(|k| named(&wsrc, hay, &m, k)).filter(|v| !v.is_empty()).map(|v| v.to_vec()).collect();
    let mut uniq = roles.clone();
    uniq.sort();
    uniq.dedup();
    let call = tg("call");
    if uniq.len() != roles.len() || named(&wsrc, hay, &m, "call").unwrap() != call.as_slice() || call == name {
        return Some(None);
    }
    let start = trace[..target[0].unwrap()].iter().filter(|&&c| c == '\n').count() as i128;
    let mut got = vec![];
    for key in ["back", "resume", "done"] {
        got.push(int10(&tg(key))?);
    }
    let want: Vec<i128> = [4, 11, 16].iter().map(|o| 4 * (start + o)).collect();
    if got != want {
        return Some(None);
    }
    let label = named(&wsrc, hay, &m, "label").unwrap();
    if re(&format!(r"\b{}\b", e(label))).find_all(part.body()).len() != 2 {
        return Some(None);
    }
    let (s, en) = nspan(&wsrc, &m, "loop");
    Some(Some(edit(&part.source, &[(s, s, cs("\n            do {")), (en, en, cs("\n            } while (0);"))])))
}

/// `_in_place_counters(part, name)`.
fn in_place_counters(part: &View, name: &[char]) -> Option<Text> {
    let src = counter_source();
    let body = words(part.body());
    let m = src.match_at(&body, 0)?;
    let head = slice(&part.clean, 0, part.opening);
    let args_re = re(&pat(&format!(
        r"\bvoid\s+{}\(\s*void\s*\*\s*(<IDENT>),\s*void\s*\*\s*(<IDENT>)\s*\)\s*$",
        e(name)
    )));
    let args = args_re.search(head, 0)?;
    let g = |n: &str| named(&src, &body, &m, n).unwrap().to_vec();
    if group(head, &args, 1) != g("object").as_slice() || group(head, &args, 2) != g("output").as_slice() {
        return None;
    }
    let mut roles: Vec<Text> = src.names.keys().map(|k| g(k)).collect();
    let n = roles.len();
    roles.sort();
    roles.dedup();
    if roles.len() != n {
        return None;
    }
    let mut changes: Vec<Edit> = vec![];
    for (previous, updated) in [("first", "updatedfirst"), ("second", "updatedsecond")] {
        let (old, new) = (st(&g(previous)), st(&g(updated)));
        let p = re(&format!(r"(?P<decl>\bs32\s+{new}\s*;)|\b{new}\s*=\s*{old}\s*(?P<op>[+-])|\b{new}\b"));
        for hit in finditer(&p, &part.clean, part.opening + 1, part.end - 1) {
            let mut replacement = cs(&old);
            if named(&p, &part.clean, &hit, "decl").map_or(false, |d| !d.is_empty()) {
                replacement = vec![];
            } else if let Some(op) = named(&p, &part.clean, &hit, "op").filter(|o| !o.is_empty()) {
                replacement = cs(&format!("{old} {}=", st(op)));
            }
            changes.push((hit[0].unwrap(), hit[1].unwrap(), replacement));
        }
    }
    Some(edit(&part.source, &changes))
}

/// `_slot_records(part, name, table, target)`.
fn slot_records(part: &View, name: &[char], tr: &Regex, table: &Caps, trace: &[char], target: &[Text]) -> Option<Option<Text>> {
    let body = normalized_integer_lines(&[part.body().to_vec()])?.remove(0);
    let ss = slot_source();
    let Some(src) = ss.match_at(&body, 0) else { return Some(None) };
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&pat(&format!(r"\bvoid\s+{}\(void \*(<IDENT>)\)\s*$", e(name))));
    let Some(sig) = sig_re.search(head, 0) else { return Some(None) };
    let s = |n: &str| named(&ss, &body, &src, n).unwrap().to_vec();
    if group(head, &sig, 1) != s("object").as_slice() {
        return Some(None);
    }
    let store_re = re(&pat(r"\*\(&(<IDENT>) \+ (<IDENT>)\) = M2C_FIELD\((<IDENT>), s32 \*, (<NUMBER>)\); "));
    let stores = finditer(&store_re, &body, src[1].unwrap(), body.len());
    let mut expect = vec![' '];
    for st_ in &stores {
        expect.extend_from_slice(&body[st_[0].unwrap()..st_[1].unwrap()]);
    }
    expect.push('}');
    if stores.len() != 3 || body[src[1].unwrap()..] != expect[..] {
        return Some(None);
    }
    let t = |n: &str| named(tr, trace, table, n).unwrap().to_vec();
    let symbols: Vec<Text> = ["a", "b", "c"].iter().map(|k| t(k)).collect();
    let fields: Vec<Text> = ["first", "second", "third"].iter().map(|k| t(k)).collect();
    let (mode, flags, kind) = (st(&s("modeoffset")), st(&s("flagoffset")), st(&s("kindoffset")));
    let needed = [
        format!("lhu $v1, {mode}($a2)"),
        format!("lhu $a2, {mode}($v1)"),
        format!("lhu $v1, {mode}($v0)"),
        format!("lhu $v0, {flags}($a2)"),
        format!("lhu $v0, {flags}($v1)"),
        format!("lw $v1, {kind}($a0)"),
        format!("lw $v0, {kind}($a0)"),
    ];
    if !needed.iter().all(|n| target.iter().any(|l| *l == cs(n))) {
        return Some(None);
    }
    let mut roles: Vec<Text> = ["slot", "offset", "mode", "masked", "state", "owner", "object"].iter().map(|k| s(k)).collect();
    roles.extend(symbols.iter().cloned());
    let n = roles.len();
    roles.sort();
    roles.dedup();
    if roles.len() != n {
        return Some(None);
    }
    for (k, store) in stores.iter().enumerate() {
        let sg: Vec<Text> = (1..=4).map(|i| group(&body, store, i).to_vec()).collect();
        if sg != vec![symbols[k].clone(), s("offset"), s("object"), fields[k].clone()] {
            return Some(None);
        }
    }
    let (slot, mode) = (st(&s("slot")), st(&s("mode")));
    let role = re(r"@([a-z]+)");
    let fill = |expression: &str| -> String {
        let ex = cs(expression);
        let mut out = String::new();
        let mut last = 0;
        for m in role.find_all(&ex) {
            out.push_str(&st(&ex[last..m[0].unwrap()]));
            out.push_str(&st(&s(&st(group(&ex, &m, 1)))));
            last = m[1].unwrap();
        }
        out.push_str(&st(&ex[last..]));
        out
    };
    let (lookup, flags, kind) = (fill(MODE), fill(FLAGS), fill(KIND));
    let guards = [
        format!("({lookup} == 2) && !({flags} & 1) && ({kind} == 3)"),
        format!("({mode} = {lookup}, ({mode} == {kind})) && ({flags} & 1) && ({mode} == 2)"),
        format!("({mode} = {lookup}, ({mode} == 1)) && ({kind} == {mode})"),
    ];
    let object = st(&s("object"));
    let writes: String = symbols
        .iter()
        .zip(&fields)
        .map(|(symbol, field)| format!("            *(&{} + {slot} * 3) = M2C_FIELD({object}, s32 *, {});\n", st(symbol), st(field)))
        .collect();
    let branches = guards.iter().map(|g| format!("if ({g}) {{\n{writes}        }}")).collect::<Vec<_>>().join(" else ");
    let masked = st(&s("masked"));
    let mask_re = re(&format!(r"\b{masked}\s*=\s*{slot}\s*&"));
    let Some(mask) = mask_re.search(part.body(), 0) else { return Some(None) };
    let start = part.opening + 1 + mask[0].unwrap();
    let fixed = format!("{slot} &= -({slot} != 6);\n    if ((u32){slot} < 4) {{\n        {branches}\n    }}\n");
    Some(Some(edit(&part.source, &[(start, part.end - 1, cs(&fixed))])))
}

/// `variants(source, name, header, rows)`; `rows` are `(mark, expected, actual)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(16..=128).contains(&rows.len()) || !rows.iter().any(|(m, _, _)| *m != cs(" ")) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    let trace: Text = target.join(&['\n'][..]);
    let cr = call_result();
    let result = cr.search(&trace, 0);
    let wr = walk();
    let walked = wr.search(&trace, 0);
    let tr = slot_table();
    let table = if contains(&trace, SLOT_MASK) && target.iter().filter(|l| **l == cs("sll $v0, $a1, 1")).count() == 3 {
        tr.search(&trace, 0)
    } else {
        None
    };
    let counters = trace.ends_with(&cs(COUNTER_WRITES))
        && target.iter().any(|l| *l == cs("addu $a3, $a3, $v1"))
        && target.iter().any(|l| *l == cs("addu $a2, $a2, $v1"));
    if !(result.is_some() || walked.is_some() || counters || table.is_some()) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let part = View { end, ..part };
    if let Some(r) = &result {
        let callee = named(&cr, &trace, r, "call").unwrap().to_vec();
        if let Some(fixed) = return_result(&part, name, header, rows, &callee)? {
            return Some(vec![("measured_narrow_call_return".to_string(), fixed)]);
        }
    }
    if let Some(w) = &walked {
        if let Some(fixed) = guarded_walk(&part, name, &wr, w, &trace)? {
            return Some(vec![("measured_guarded_walk_scope".to_string(), fixed)]);
        }
    }
    if counters {
        if let Some(fixed) = in_place_counters(&part, name) {
            return Some(vec![("measured_paired_counter_updates".to_string(), fixed)]);
        }
    }
    if let Some(t) = &table {
        if let Some(fixed) = slot_records(&part, name, &tr, t, &trace, &target)? {
            return Some(vec![("measured_slot_record_stride".to_string(), fixed)]);
        }
    }
    let _ = strip;
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_lifetimes.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
