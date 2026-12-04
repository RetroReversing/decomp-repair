//! stack_read_retry.py: a word-aligned read buffer and the measured KMC retry paths. Public: [`applies`],
//! [`rewrite`], [`inline_applies`], [`rewrite_inline`]. `None` (answered `ni`): `measured_stack_drafts::lines_of` hands
//! over (a non-ASCII digit after `$`), or a literal does not fit 128 bits; the Python answers those.
use super::integer_repair_support::view;
use super::large_stack_drafts::shape;
use super::measured_stack_drafts::lines_of;
use super::mips::hex_to_decimal;
use super::pattern_repairs::{py_int, re, re_m, rstrip, slice, Edit};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const IDENT: &str = r"[A-Za-z_]\w*";
const PREFIX: &str = "__repair_read_";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn pat(p: &str) -> String {
    p.replace("<READ>", READ).replace("<NUM>", r"\d+").replace("<LABEL>", r"\.L\w+").replace("<IDENT>", IDENT)
}

const READ: &str = r"lw \$a0, (?P<handle><NUM>)\(\$s0\)\nlw \$a1, (?P<channel><NUM>)\(\$s0\)\naddiu \$a2, \$zero, (?P<page><NUM>)\njal (?P<read><IDENT>)\naddiu \$a3, \$sp, (?P<buffer><NUM>)\n";

fn target_rx() -> Regex {
    rx(
        &[&cs("(?:"), &cs(&pat(concat!(
            r"addiu \$sp, \$sp, -(?P<frame><NUM>)\nsw \$s0, (?P<save><NUM>)\(\$sp\)\nmove \$s0, \$a0\nsw \$ra, (?P<return><NUM>)\(\$sp\)\nlbu \$v0, (?P<flag><NUM>)\(\$s0\)\nbeqz \$v0, (?P<entry><LABEL>)\nnop\njal (?P<select><IDENT>)\nmove \$a1, \$zero\nmove \$v1, \$v0\naddiu \$v0, \$zero, (?P<retry><NUM>)\nbne \$v1, \$v0, (?P<selected><LABEL>)\nmove \$a0, \$s0\n",
            r"jal (?P=select)\nmove \$a1, \$zero\nmove \$v1, \$v0\n(?P=selected):\nbnez \$v1, (?P<exit><LABEL>)\nmove \$v0, \$v1\n(?P=entry):\n<READ>",
            r"move \$v1, \$v0\nbeqz \$v1, (?P<compare_label><LABEL>)\naddiu \$v0, \$zero, (?P=retry)\nbne \$v1, \$v0, (?P=exit)\nmove \$v0, \$v1\n",
            r"lw \$a0, (?P=handle)\(\$s0\)\nlw \$a1, (?P=channel)\(\$s0\)\naddiu \$a2, \$zero, (?P=page)\njal (?P=read)\naddiu \$a3, \$sp, (?P=buffer)\n",
            r"move \$v1, \$v0\nbnez \$v1, (?P=exit)\nnop\n(?P=compare_label):\naddiu \$a0, \$s0, (?P<record><NUM>)\naddiu \$a1, \$sp, (?P=buffer)\njal (?P<compare><IDENT>)\naddiu \$a2, \$zero, (?P<length><NUM>)\n",
            r"sltu \$v0, \$zero, \$v0\nsll \$v0, \$v0, 1\n(?P=exit):\nlw \$ra, (?P=return)\(\$sp\)\nlw \$s0, (?P=save)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)"
        ))), &cs(r")\Z")],
        0,
    )
}

fn inline_rx() -> Regex {
    rx(
        &[&cs("(?:"), &cs(&pat(concat!(
            r"addiu \$sp, \$sp, -(?P<frame><NUM>)\nsw \$s0, (?P<save><NUM>)\(\$sp\)\nmove \$s0, \$a0\nsw \$ra, (?P<return><NUM>)\(\$sp\)\nlbu \$v0, (?P<flag><NUM>)\(\$s0\)\nbeqz \$v0, (?P<entry><LABEL>)\nnop\njal (?P<select><IDENT>)\nsb \$zero, (?P=flag)\(\$s0\)\nmove \$v1, \$v0\nbnez \$v1, (?P<exit><LABEL>)\nnop\n(?P=entry):\n<READ>",
            r"move \$v1, \$v0\nbeqz \$v1, (?P<first_compare><LABEL>)\naddiu \$v0, \$zero, (?P<retry><NUM>)\nbne \$v1, \$v0, (?P=exit)\nmove \$v0, \$v1\n",
            r"lw \$a0, (?P=handle)\(\$s0\)\nlw \$a1, (?P=channel)\(\$s0\)\naddiu \$a2, \$zero, (?P=page)\njal (?P=read)\naddiu \$a3, \$sp, (?P=buffer)\n",
            r"move \$v1, \$v0\nbeqz \$v1, (?P<compare><LABEL>)\nmove \$a0, \$zero\nj (?P=exit)\nnop\n(?P<mismatch><LABEL>):\nj (?P=exit)\naddiu \$v0, \$zero, (?P<failure><NUM>)\n",
            r"(?P=first_compare):\nmove \$a0, \$zero\n(?P=compare):\naddiu \$a1, \$sp, (?P=buffer)\n(?P<loop><LABEL>):\naddu \$v0, \$s0, \$a0\nlbu \$v1, (?P<record><NUM>)\(\$v0\)\n",
            r"lbu \$v0, (?:0)?\(\$a1\)\nbne \$v1, \$v0, (?P=mismatch)\naddiu \$a0, \$a0, 1\nslti \$v0, \$a0, (?P<length><NUM>)\nbnez \$v0, (?P=loop)\naddiu \$a1, \$a1, 1\n",
            r"move \$v0, \$zero\n(?P=exit):\nlw \$ra, (?P=return)\(\$sp\)\nlw \$s0, (?P=save)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)"
        ))), &cs(r")\Z")],
        0,
    )
}

/// `_decimal(text)`: `0x...` literals written in decimal.
fn decimal(text: &[char]) -> Text {
    let r = re(r"(?<!\w)0x[0-9a-fA-F]+\b");
    let mut out = vec![];
    let mut last = 0;
    for m in r.find_all(text) {
        let (s, en) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[last..s]);
        out.extend(hex_to_decimal(&text[s + 2..en]).chars());
        last = en;
    }
    out.extend_from_slice(&text[last..]);
    out
}

struct Evidence {
    rx: Regex,
    text: Text,
    caps: Caps,
}

impl Evidence {
    fn get(&self, name: &str) -> Text {
        let k = self.rx.names[name];
        self.text[self.caps[2 * k].unwrap()..self.caps[2 * k + 1].unwrap()].to_vec()
    }
}

/// `_evidence(asm, pattern)`: `Ok(None)` is Python's `None`; `Err(())` hands over.
fn evidence(asm: &[char], pattern: Regex) -> Result<Option<Evidence>, ()> {
    if !asm.contains(&'l') || !super::pattern_repairs::contains(asm, "lbu") || !super::pattern_repairs::contains(asm, "jal") {
        return Ok(None);
    }
    let lines = lines_of(asm).ok_or(())?;
    let kept: Vec<Text> = lines
        .iter()
        .filter(|l| !(l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel "))))
        .map(|l| {
            let mut out = vec![];
            for w in l.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.extend_from_slice(w);
            }
            out
        })
        .collect();
    let text: Text = kept.join(&['\n'][..]);
    let moves = re_m(r"^addu (\$\w+), (\$\w+), \$zero$");
    let mut out: Text = vec![];
    let mut last = 0;
    for m in moves.find_all(&text) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend(cs("move "));
        out.extend_from_slice(&text[m[2].unwrap()..m[3].unwrap()]);
        out.extend(cs(", "));
        out.extend_from_slice(&text[m[4].unwrap()..m[5].unwrap()]);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    let dec = decimal(&out);
    let Some(caps) = pattern.match_at(&dec, 0) else { return Ok(None) };
    let ev = Evidence { rx: pattern, text: dec, caps };
    let mut nums = vec![];
    for key in ["buffer", "length", "save", "return", "frame"] {
        nums.push(py_int(&ev.get(key), 10).ok_or(())?);
    }
    let (buffer, length, save, ret, frame) = (nums[0], nums[1], nums[2], nums[3], nums[4]);
    if !(16 <= buffer && buffer < save) || buffer % 4 != 0 || !(4 <= length && length <= 64) || length % 4 != 0 || buffer + length != save || ret != save + 4 || ret + 4 != frame {
        return Ok(None);
    }
    Ok(Some(ev))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(evidence(asm, target_rx()).ok()?.is_some())
}

/// `inline_applies(asm)`.
pub fn inline_applies(asm: &[char]) -> Option<bool> {
    Some(evidence(asm, inline_rx()).ok()?.is_some())
}

fn source_shape(t: &Evidence, arg: &str, current: bool) -> Regex {
    let g = |k: &str| st(&t.get(k));
    let (select, read, compare) = (g("select"), g("read"), g("compare"));
    let (flag, handle, channel, page, record, length, retry) = (g("flag"), g("handle"), g("channel"), g("page"), g("record"), g("length"), g("retry"));
    let read_args = format!("M2C_FIELD({arg}, s32 *, {handle}), M2C_FIELD({arg}, s32 *, {channel}), {page}");
    let kind = if current { "s32" } else { "M2C_UNK" };
    let bank = if current { "@temp" } else { "@bank" };
    let bank_declaration = if current { "" } else { "s32 @bank;" };
    shape(
        &format!(
            "{kind} @buffer; s32 @temp; s32 @result; {bank_declaration} if (M2C_FIELD({arg}, u8 *, {flag}) != 0) {{ {bank} = {select}(NULL); if ({bank} == {retry}) {{ {bank} = {select}({arg}, 0); }} @result = {bank}; if ({bank} == 0) {{ goto @entry; }} }} else {{ @entry: @temp = {read}({read_args}, &@buffer); if ((@temp == 0) || ((@result = @temp, (@temp == {retry})) && (@result = {read}({read_args}, &@buffer), (@result == 0)))) {{ @result = ({compare}({arg} + {record}, &@buffer, {length}) != 0) * 2; }} }} return @result;"
        ),
        &[],
    )
}

fn inline_source(t: &Evidence, arg: &str, current: bool) -> Regex {
    let g = |k: &str| st(&t.get(k));
    let (flag, handle, channel, page, record, length, retry, failure) =
        (g("flag"), g("handle"), g("channel"), g("page"), g("record"), g("length"), g("retry"), g("failure"));
    let (select, read) = (g("select"), g("read"));
    let read_args = format!("M2C_FIELD({arg}, s32 *, {handle}), M2C_FIELD({arg}, s32 *, {channel}), {page}");
    let retry_decl = if current { "" } else { "s32 @second;" };
    let buffer_result = if current { "@first" } else { "@second" };
    let phase_decl = if current { "s32 @phase;" } else { "" };
    let phase = if current { "@phase" } else { "@result" };
    shape(
        &format!(
            "u8 @buffer; {retry_decl} s32 @first; s32 @index; s32 @result; {phase_decl} u8 *@cursor; if ((M2C_FIELD({arg}, u8 *, {flag}) == 0) || (M2C_FIELD({arg}, u8 *, {flag}) = 0U, @result = {select}(), (@result == 0))) {{ @first = {read}({read_args}, &@buffer); if (@first != 0) {{ {phase} = @first; if (@first == {retry}) {{ {buffer_result} = {read}({read_args}, &@buffer); @index = 0; if ({buffer_result} != 0) {{ return {buffer_result}; }} goto @entry; }} return {phase}; }} @index = 0; @entry: @cursor = &@buffer; @loop: @index += 1; if (M2C_FIELD(({arg} + @index), u8 *, {record}) == *@cursor) {{ @cursor += 1; if (@index >= {length}) {{ @result = 0; return @result; }} goto @loop; }} return {failure}; }} return @result;"
        ),
        &[],
    )
}

/// The shared front of `rewrite` and `rewrite_inline`: `(arg, start, end, draft matches)`; `Ok(None)` is Python's `None`.
fn locate(
    source: &[char],
    name: &[char],
    header: &[char],
    ev: &Evidence,
    sig_type: &str,
    make: &dyn Fn(&Evidence, &str, bool) -> Regex,
) -> Result<Option<(Text, usize, usize, super::integer_repair_support::View)>, ()> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let sig = re(&format!(r"\b{sig_type}\s+{}\(void \*(?P<arg>{IDENT})\)\s*$", e(name)));
    let head = slice(&part.clean, 0, part.opening);
    let Some(m) = sig.search(head, 0) else { return Ok(None) };
    let k = sig.names["arg"];
    let arg = head[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
    let start = part.opening + 1;
    let end = (start..part.end.min(part.clean.len())).rev().find(|&i| part.clean[i] == '}').ok_or(())?;
    let mut words: Text = vec![];
    for w in decimal(&part.clean[start..end]).split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !words.is_empty() {
            words.push(' ');
        }
        words.extend_from_slice(w);
    }
    let mut found = None;
    for current in [false, true] {
        let r = make(ev, &st(&arg), current);
        if let Some(c) = r.match_at(&words, 0) {
            found = Some((r, c));
            break;
        }
    }
    let Some((r, c)) = found else { return Ok(None) };
    let mut groups: Vec<Text> = vec![];
    for i in 1..=r.groups {
        groups.push(match (c[2 * i], c[2 * i + 1]) {
            (Some(a), Some(b)) => words[a..b].to_vec(),
            _ => vec![],
        });
    }
    let mut uniq = groups.clone();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != groups.len() || groups.contains(&arg) {
        return Ok(None);
    }
    let _ = (header, rstrip);
    Ok(Some((arg, start, end, part)))
}

fn guards(source: &[char], header: &[char]) -> bool {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    !super::pattern_repairs::contains(source, "M2C_FIELD") || super::pattern_repairs::contains(&both, PREFIX)
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    if guards(source, header) {
        return Some(None);
    }
    let Some(target) = evidence(asm, target_rx()).ok()? else { return Some(None) };
    let Some((arg, start, end, _)) = locate(source, name, header, &target, "s32", &source_shape).ok()? else { return Some(None) };
    let arg = st(&arg);
    let g = |k: &str| st(&target.get(k));
    let (select, read, compare) = (g("select"), g("read"), g("compare"));
    let (flag, handle, channel, page, record, length, retry) = (g("flag"), g("handle"), g("channel"), g("page"), g("record"), g("length"), g("retry"));
    let (buffer, error) = (format!("{PREFIX}buffer"), format!("{PREFIX}error"));
    let read_args = format!("M2C_FIELD({arg}, s32 *, {handle}), M2C_FIELD({arg}, s32 *, {channel}), {page}, {buffer}");
    let words = py_int(&target.get("length"), 10)? / 4;
    let body = format!(
        "\n    s32 {buffer}[{words}];\n    s32 {error};\n\n    if (M2C_FIELD({arg}, u8 *, {flag}) != 0) {{\n        {error} = {select}({arg}, 0);\n        if ({error} == {retry}) {{\n            {error} = {select}({arg}, 0);\n        }}\n        if ({error} != 0) {{\n            return {error};\n        }}\n    }}\n    {error} = {read}({read_args});\n    if ({error} != 0) {{\n        if ({error} != {retry}) {{\n            return {error};\n        }}\n        {error} = {read}({read_args});\n        if ({error} != 0) {{\n            return {error};\n        }}\n    }}\n    return ({compare}((char *){arg} + {record}, {buffer}, {length}) != 0) * 2;\n"
    );
    let edits: Vec<Edit> = vec![(start, end, cs(&body))];
    Some(Some(super::integer_repair_support::edit(source, &edits)))
}

/// `rewrite_inline(source, name, asm, header='')`.
pub fn rewrite_inline(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    if guards(source, header) {
        return Some(None);
    }
    let Some(target) = evidence(asm, inline_rx()).ok()? else { return Some(None) };
    let Some((arg, start, end, _)) = locate(source, name, header, &target, "s32", &inline_source).ok()? else { return Some(None) };
    let arg = st(&arg);
    let g = |k: &str| st(&target.get(k));
    let (flag, handle, channel, page, record, length, retry, failure) =
        (g("flag"), g("handle"), g("channel"), g("page"), g("record"), g("length"), g("retry"), g("failure"));
    let (select, read) = (g("select"), g("read"));
    let (buffer, error, index, cursor, item, compare) = (
        format!("{PREFIX}buffer"),
        format!("{PREFIX}error"),
        format!("{PREFIX}index"),
        format!("{PREFIX}cursor"),
        format!("{PREFIX}item"),
        format!("{PREFIX}compare"),
    );
    let args = format!("M2C_FIELD({arg}, s32 *, {handle}), M2C_FIELD({arg}, s32 *, {channel}), {page}, {buffer}");
    let body = format!(
        "\n    u8 {buffer}[{length}];\n    s32 {error};\n    s32 {index};\n    u8 *{cursor};\n\n    if (M2C_FIELD({arg}, u8 *, {flag}) != 0) {{\n        M2C_FIELD({arg}, u8 *, {flag}) = 0;\n        {error} = {select}();\n        if ({error} != 0) return {error};\n    }}\n    {error} = {read}({args});\n    if ({error} == 0) goto {compare};\n    if ({error} != {retry}) return {error};\n    {error} = {read}({args});\n    if ({error} != 0) return {error};\n{compare}:\n    for ({index} = 0, {cursor} = {buffer}; {index} < {length}; {index}++, {cursor}++) {{\n        u8 *{item} = (u8 *){arg} + {index};\n        if ({item}[{record}] != *{cursor}) return {failure};\n    }}\n    return 0;\n"
    );
    let edits: Vec<Edit> = vec![(start, end, cs(&body))];
    Some(Some(super::integer_repair_support::edit(source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let header = a.get(3).map_or(vec![], |c| text(c));
    Some(match name {
        "stack_read_retry.applies" => applies(&text(a[0])).map_or("ni".to_string(), b),
        "stack_read_retry.inline_applies" => inline_applies(&text(a[0])).map_or("ni".to_string(), b),
        "stack_read_retry.rewrite" => match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
            Some(r) => opt(r, |t| s(&t)),
            None => "ni".to_string(),
        },
        "stack_read_retry.rewrite_inline" => match rewrite_inline(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
            Some(r) => opt(r, |t| s(&t)),
            None => "ni".to_string(),
        },
        _ => return None,
    })
}
