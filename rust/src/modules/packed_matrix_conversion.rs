//! packed_matrix_conversion.py: recover row indexing and packed word cursors for a measured KMC conversion.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. `None` (`ni`) only where the Python raises
//! (`abi_register_names` on a register number it cannot read) or indexes from the end (`rfind` of `}` finding nothing).
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{re, slice};
use super::{cs, escape, rx};
use crate::pyre::{IGNORECASE, MULTILINE};

type Text = Vec<char>;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn target() -> crate::pyre::Regex {
    let (freg, label) = (r"\$f\w+", r"\.L\w+");
    let (high, scale, zero) = (r"(?:\(0xFFFF0000 >> 16\)|0xFFFF)", r"(?:\(0x47800000 >> 16\)|0x4780)", "(?:0x0|0)?");
    let p = format!(
        r"^move \$t0, \$a1\naddiu \$t1, \$t0, (?:0x20|32)\nmove \$t3, \$zero\nlui \$at, {scale}\nmtc1 \$at, (?P<scale>{freg})\nlui \$t4, {high}\nmove \$t2, \$a0\n(?P<outer>{label}):\nmove \$a3, \$zero\nmove \$a2, \$t2\n(?P<inner>{label}):\nlwc1 (?P<first>{freg}), {zero}\(\$a2\)\nmul.s (?P=first), (?P=first), (?P=scale)\nlwc1 (?P<second>{freg}), (?:0x4|4)\(\$a2\)\nmul.s (?P=second), (?P=second), (?P=scale)\naddiu \$a2, \$a2, (?:0x8|8)\naddiu \$a3, \$a3, (?:0x1|1)\ntrunc.w.s (?P<trunc>{freg}), (?P=first)\nmfc1 \$a0, (?P=trunc)\ntrunc.w.s (?P=first), (?P=second)\nmfc1 \$a1, (?P=first)\nand \$v0, \$a0, \$t4\nsrl \$v1, \$a1, (?:0x10|16)\nor \$v0, \$v0, \$v1\nsw \$v0, {zero}\(\$t0\)\naddiu \$t0, \$t0, (?:0x4|4)\nsll \$a0, \$a0, (?:0x10|16)\nand \$a0, \$a0, \$t4\nandi \$a1, \$a1, 0xFFFF\nor \$a0, \$a0, \$a1\nsw \$a0, {zero}\(\$t1\)\nslti \$v0, \$a3, (?:0x2|2)\nbnez \$v0, (?P=inner)\naddiu \$t1, \$t1, (?:0x4|4)\naddiu \$t3, \$t3, (?:0x1|1)\nslti \$v0, \$t3, (?:0x4|4)\nbnez \$v0, (?P=outer)\naddiu \$t2, \$t2, (?:0x10|16)\njr \$ra\nnop$\Z"
    );
    rx(&[&cs(&p)], MULTILINE | IGNORECASE)
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    if !super::pattern_repairs::contains(asm, "trunc.w.s") || !super::pattern_repairs::contains(asm, "mul.s") {
        return Some(false);
    }
    let mut joined: Vec<Text> = vec![];
    for l in lines_of(asm)? {
        if l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel ")) {
            continue;
        }
        joined.push(collapse(&l));
    }
    let lines: Text = joined.join(&'\n');
    // re.sub(r'(?m)^addu (\$\w+), (\$\w+), \$zero$', r'move \1, \2', lines)
    let pat = rx(&[&cs(r"^addu (\$\w+), (\$\w+), \$zero$")], MULTILINE);
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in pat.find_all(&lines) {
        out.extend_from_slice(&lines[at..m[0].unwrap()]);
        out.extend(cs("move "));
        out.extend_from_slice(&lines[m[2].unwrap()..m[3].unwrap()]);
        out.extend(cs(", "));
        out.extend_from_slice(&lines[m[4].unwrap()..m[5].unwrap()]);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&lines[at..]);
    Some(target().match_at(&out, 0).is_some())
}

const DRAFT: &str = "
    f32 @second;
    f32 @first;
    {pointer} *@integer;
    {pointer} *@fraction;
    s32 @fixfirst;
    s32 @fixsecond;
    s32 @pair;
    s32 @row;
    void *@cursor;
    void *@rowbase;

    @integer = @dest;
    @fraction = @integer + 0x20;
    {initialize}
    do {
        @pair = 0;
        @cursor = @rowbase;
    @label:
        @first = M2C_FIELD(@cursor, f32 *, 0) * 65536.0f;
        @second = M2C_FIELD(@cursor, f32 *, 4) * 65536.0f;
        @cursor += 8;
        @pair += 1;
        @fixfirst = (s32) @first;
        @fixsecond = (s32) @second;
        {store}@integer = (@fixfirst & 0xFFFF0000) | ((u32) @fixsecond >> 0x10);
        @integer += 4;
        {store}@fraction = ((@fixfirst << 0x10) & 0xFFFF0000) | (@fixsecond & 0xFFFF);
        @fraction += 4;
        if (@pair < 2) {
            goto @label;
        }
        @row += 1;
        @rowbase += 0x10;
    } while (@row < 4);
";

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    let mut hay = source.to_vec();
    hay.extend_from_slice(header);
    if !super::pattern_repairs::contains(source, "65536.0f") || super::pattern_repairs::contains(&hay, "__repair_matrix_") || !applies(asm)? {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let sig_re = re(&format!(r"\bvoid\s+{}\(void \*(?P<input>{IDENT}), s32 \*(?P<dest>{IDENT})\)\s*$", e(name)));
    let Some(sig) = sig_re.search(slice(&part.clean, 0, part.opening), 0) else { return Some(None) };
    let start = part.opening + 1;
    let hi = part.end.min(part.clean.len());
    let end = (start..hi).rev().find(|&i| part.clean[i] == '}')?;
    let text = collapse(slice(&part.clean, start, end));
    let mut found = None;
    for (pointer, store) in [("s32", "*"), ("char", "*(s32 *)")] {
        for initialize in ["@row = 0; @rowbase = @input;", "@rowbase = @input; @row = 0;"] {
            let t = DRAFT.replace("{pointer}", pointer).replace("{store}", store).replace("{initialize}", initialize);
            let sh = shape(&t, &[]);
            if let Some(m) = sh.match_at(&text, 0) {
                found = Some((sh, m));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let Some((sh, m)) = found else { return Some(None) };
    let g = |k: &str| -> Text { slice(&text, m[2 * sh.names[k]].unwrap(), m[2 * sh.names[k] + 1].unwrap()).to_vec() };
    let sg = |k: usize| slice(&part.clean, sig[2 * k].unwrap(), sig[2 * k + 1].unwrap()).to_vec();
    let mut all: Vec<Text> = vec![];
    let mut idx: Vec<usize> = sh.names.values().copied().collect();
    idx.sort();
    for i in idx {
        all.push(slice(&text, m[2 * i].unwrap(), m[2 * i + 1].unwrap()).to_vec());
    }
    let (input, dest) = (g("input"), g("dest"));
    let unique = (0..all.len()).all(|i| !all[..i].contains(&all[i]));
    if input != sg(sig_re.names["input"]) || dest != sg(sig_re.names["dest"]) || !unique {
        return Some(None);
    }
    let (input, dest) = (st(&input), st(&dest));
    let body = format!(
        "\n    float (*__repair_matrix_rows)[4] = (float (*)[4]){input};\n    int __repair_matrix_row, __repair_matrix_pair;\n    int __repair_matrix_first, __repair_matrix_second;\n    int *__repair_matrix_integer, *__repair_matrix_fraction;\n\n    __repair_matrix_integer = (int *){dest};\n    __repair_matrix_fraction = (int *)((u8 *){dest} + 0x20);\n\n    for (__repair_matrix_row = 0; __repair_matrix_row < 4; __repair_matrix_row++)\n    for (__repair_matrix_pair = 0; __repair_matrix_pair < 2; __repair_matrix_pair++) {{\n        __repair_matrix_first = (long)(__repair_matrix_rows[__repair_matrix_row][__repair_matrix_pair * 2] * (float)0x10000);\n        __repair_matrix_second = (long)(__repair_matrix_rows[__repair_matrix_row][__repair_matrix_pair * 2 + 1] * (float)0x10000);\n        *(__repair_matrix_integer++) = (__repair_matrix_first & 0xffff0000) | ((u32)__repair_matrix_second >> 16);\n        *(__repair_matrix_fraction++) = (((u32)__repair_matrix_first << 16) & 0xffff0000) | (__repair_matrix_second & 0xffff);\n    }}\n"
    );
    Some(Some(edit(source, &[(start, end, cs(&body))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packed_matrix_conversion.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "packed_matrix_conversion.rewrite" => {
            let header = a.get(3).map_or(vec![], |c| text(c));
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        _ => None,
    }
}
