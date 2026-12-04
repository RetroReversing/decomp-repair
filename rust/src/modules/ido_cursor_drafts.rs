//! ido_cursor_drafts.py: recover typed byte cursors and word-sized formals in measured IDO drafts.
//! `None`/`ni`: a hexadecimal literal Python's `int` reads differently from `py_int`.
use super::csource::sub_with;
use super::integer_repair_support::{edit, view};
use super::large_stack_drafts::shape;
use super::mips_returns::instructions;
use super::pattern_repairs::{close, contains, py_int, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Word,
    Compressed,
    Biased,
}

const WORD: &str = "
    void *@original; void *@next;
    @original = *@cursor; @next = @original + 1;
    *@cursor = @next; *@cursor = @next + 1;
    return (s16) (M2C_FIELD(@original, u8 *, 1) | (s16) (M2C_FIELD(@original, u8 *, 0) << 8));
";
const COMPRESSED: &str = "
    u8 @value; void *@next; void *@original;
    @original = *@cursor; @value = M2C_FIELD(@original, u8 *, 0);
    @next = @original + 1; *@cursor = @next;
    if (@value & 0x80) {
        @value = (M2C_FIELD(@original, u8 *, 1) | ((@value << 8) & 0x7F00)) & 0xFFFF;
        *@cursor = @next + 1;
    }
    return @value;
";
const BIASED: &str = "
    s32 @index; u8 *@input; void *@next;
    M2C_FIELD(@out, s8 *, 0) = @first;
    M2C_FIELD(@out, s8 *, 1) = @second;
    @index = 0; @next = @out; @input = @bytes;
    do {
        @index += 1; @next += 1;
        M2C_FIELD(@next, s8 *, 1) = (s8) (*@input - 0x61);
        @input += 1;
    } while (@index != 3);
    M2C_FIELD(@out, s8 *, 5) = (s8) @lastfirst;
    M2C_FIELD(@out, s8 *, 6) = (s8) @lastsecond;
    M2C_FIELD(@out, s8 *, 7) = (s8) @lastthird;
";

const WORD_ASM: &str = "lw $a1, 0($a0)\nlbu $v1, 0($a1)\naddiu $t6, $a1, 1\nsw $t6, 0($a0)\nlbu $t7, 0($t6)\nsll $v1, $v1, 8\nsll $v1, $v1, 16\nsra $v1, $v1, 16\nor $v1, $t7, $v1\nsll $v1, $v1, 16\naddiu $t8, $t6, 1\nsw $t8, 0($a0)\njr $ra\nsra $v0, $v1, 16";
const COMPRESSED_ASM: &str = "lw $v0, 0($a0)\nlbu $v1, 0($v0)\naddiu $t6, $v0, 1\nsw $t6, 0($a0)\nandi $t7, $v1, 128\nbeqz $t7, .Lexit\nmove $a1, $v1\nlbu $t8, 0($t6)\nsll $v1, $a1, 8\nandi $v1, $v1, 32512\naddiu $t9, $t6, 1\nor $v1, $t8, $v1\nandi $v1, $v1, 65535\nsw $t9, 0($a0)\njr $ra\nmove $v0, $v1";
const BIASED_ASM: &str = "sb $a1, 0($a0)\nsb $a2, 1($a0)\naddiu $a1, $zero, 3\nmove $v0, $zero\nmove $v1, $a0\nmove $t0, $a3\nlbu $t6, 0($t0)\naddiu $v0, $v0, 1\naddiu $v1, $v1, 1\naddiu $t7, $t6, -97\nsb $t7, 1($v1)\nbne $v0, $a1, .Lloop\naddiu $t0, $t0, 1\nlw $t8, 16($sp)\nsb $t8, 5($a0)\nlw $t9, 20($sp)\nsb $t9, 6($a0)\nlw $t1, 24($sp)\njr $ra\nsb $t1, 7($a0)";

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name, asm, header='')`. `None`: Python would raise.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let e = st(&escape(name));
    if asm.is_empty()
        || !contains(source, "M2C_FIELD(")
        || (!contains(source, "void **") && !contains(source, "s8 *"))
        || re(&format!(r"\b{e}\s*\(")).search(header, 0).is_some()
    {
        return Some(vec![]);
    }
    let mut ops: Vec<Text> = instructions(asm).iter().map(|r| words(r)).collect();
    let branch = match ops.len() {
        16 => Some((14usize, ".Lexit")),
        20 => Some((6, ".Lloop")),
        _ => None,
    };
    if let Some((index, canonical)) = branch {
        let labels = re_m(r"^\s*(\.L\w+):\s*$").find_all(asm);
        if labels.len() != 1 {
            return Some(vec![]);
        }
        let label = asm[labels[0][2].unwrap()..labels[0][3].unwrap()].to_vec();
        let mut key = label.clone();
        key.push(':');
        let at = (0..asm.len()).find(|&i| asm[i..].starts_with(&key))?;
        let following = &asm[at + key.len()..];
        if ops.len() as isize - instructions(following).len() as isize != index as isize {
            return Some(vec![]);
        }
        ops = ops.iter().map(|r| replace_all(r, &label, &cs(canonical))).collect();
    }
    let text: Text = ops.join(&'\n');
    let mut bad = false;
    let text = sub_with(&re(r"(?<!\w)-?0x[\da-fA-F]+\b"), &text, |t, m| match py_int(&t[m[0].unwrap()..m[1].unwrap()], 16) {
        Some(v) => cs(&v.to_string()),
        None => {
            bad = true;
            vec![]
        }
    });
    if bad {
        return None;
    }
    let text = sub_with(&re_m(r"^(?:or|addu) (\$\w+), (\$\w+), \$zero$"), &text, |t, m| {
        let mut o = cs("move ");
        o.extend_from_slice(&t[m[2].unwrap()..m[3].unwrap()]);
        o.extend(cs(", "));
        o.extend_from_slice(&t[m[4].unwrap()..m[5].unwrap()]);
        o
    });
    let Some((kind, family, tpl)) = [
        (WORD_ASM, Kind::Word, "initial_ido_word_cursor", WORD),
        (COMPRESSED_ASM, Kind::Compressed, "initial_ido_variable_word_cursor", COMPRESSED),
        (BIASED_ASM, Kind::Biased, "initial_ido_biased_byte_copy", BIASED),
    ]
    .iter()
    .find(|(k, ..)| text == cs(k))
    .map(|(_, k, f, t)| (*k, *f, *t))
    else {
        return Some(vec![]);
    };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&c| c != 0) else { return Some(vec![]) };
    let rx = shape(tpl, &[]);
    let inner = words(slice(&part.clean, part.opening + 1, end - 1));
    let Some(m) = rx.match_at(&inner, 0) else { return Some(vec![]) };
    let mut values: Vec<Text> = rx.names.values().map(|&k| inner[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()).collect();
    values.sort();
    values.dedup();
    if values.len() != rx.names.len() {
        return Some(vec![]);
    }
    let role = |n: &str| -> String { let k = rx.names[n]; st(&inner[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]) };
    let candidate = if kind == Kind::Biased {
        biased(&part, name, &role, end)
    } else {
        cursor(&part, name, header, &role("cursor"), end, kind == Kind::Compressed)
    };
    Some(candidate.map(|c| vec![(cs(family), c)]).unwrap_or_default())
}

fn cursor(part: &super::integer_repair_support::View, name: &[char], header: &[char], cursor: &str, end: usize, compressed: bool) -> Option<Text> {
    let before = if compressed { "u8" } else { "s16" };
    let e = st(&escape(name));
    let sig = re(&format!(r"\b({before})\s+{e}\(\s*(void\s*\*\s*\*)\s*{cursor}\s*\)\s*$")).search(slice(&part.clean, 0, part.opening), 0)?;
    let body = if compressed {
        format!(
            "
    u8 *__repair_input = *{cursor};
    s32 __repair_value = *__repair_input;
    s32 __repair_original = __repair_value;
    *{cursor} = __repair_input + 1;
    if (__repair_value & 0x80) {{
        __repair_value = __repair_original << 8;
        while (0) {{ __repair_value += 1; }}
        __repair_value &= 0x7F00;
        while (0) {{ __repair_value += 1; }}
        __repair_value = **{cursor} | __repair_value;
        __repair_value &= 0xFFFF;
        (*{cursor})++;
    }}
    return __repair_value;
"
        )
    } else {
        format!(
            "
    s16 __repair_value = *(*{cursor})++ << 8;
    __repair_value = *(*{cursor})++ | __repair_value;
    return __repair_value;
"
        )
    };
    let mut both = part.clean.clone();
    both.extend_from_slice(header);
    if re(r"\b__repair_(?:input|value|original)\b").search(&both, 0).is_some() {
        return None;
    }
    let (ts, te) = (sig[4].unwrap(), sig[5].unwrap());
    let mut edits = vec![(ts, te, cs("u8 **")), (part.opening + 1, end - 1, cs(&body))];
    if compressed {
        edits.push((sig[2].unwrap(), sig[3].unwrap(), cs("s32")));
    }
    Some(edit(&part.source, &edits))
}

fn biased(part: &super::integer_repair_support::View, name: &[char], role: &dyn Fn(&str) -> String, end: usize) -> Option<Text> {
    let (out, first, second, data) = (role("out"), role("first"), role("second"), role("bytes"));
    let (lf, ls, lt) = (role("lastfirst"), role("lastsecond"), role("lastthird"));
    let e = st(&escape(name));
    let sig = re(&format!(
        r"\bvoid\s+{e}\((\s*void\s*\*\s*{out}\s*,\s*s8\s+{first}\s*,\s*s8\s+{second}\s*,\s*u8\s*\*\s*{data}\s*,\s*s32\s+{lf}\s*,\s*s32\s+{ls}\s*,\s*s32\s+{lt}\s*)\)\s*$"
    ))
    .search(slice(&part.clean, 0, part.opening), 0)?;
    let (index, pointer, input) = (role("index"), role("next"), role("input"));
    let declaration = format!("s8 *{out}, s32 {first}, s32 {second}, u8 *{data}, s32 {lf}, s32 {ls}, s32 {lt}");
    let body = format!(
        "
    s32 {index};
    s8 *{pointer};
    u8 *{input};
    {out}[0] = {first};
    {out}[1] = {second};
    for ({index} = 0, {pointer} = {out}, {input} = {data}; {index} < 3;) {{
        {index}++;
        {pointer}++;
        {pointer}[1] = *{input} - 0x61;
        {input}++;
    }}
    {out}[5] = {lf};
    {out}[6] = {ls};
    {out}[7] = {lt};
"
    );
    Some(edit(&part.source, &[(sig[2].unwrap(), sig[3].unwrap(), cs(&declaration)), (part.opening + 1, end - 1, cs(&body))]))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let t = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "ido_cursor_drafts.variants" => {
            let header = a.get(3).map_or(vec![], |h| t(h));
            Some(variants(&text(a[0]), &text(a[1]), &t(a[2]), &header).map_or("ni".into(), |v| list(&v, |(f, x)| tuple(&[s(f), s(x)]))))
        }
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused(_: Regex) {}
