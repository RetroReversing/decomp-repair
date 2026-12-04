//! measured_indexed_record_layout.py: a measured indexed record layout from related address symbols.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or an address beyond an `i128`.
use super::integer_repair_support::{edit, view};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, find_text, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn collapse(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

/// `_address(name)`: the hex address of a `D_XXXXXXXX` symbol.
fn address(name: &[char]) -> Option<i128> {
    let m = re(r"(?:D_([0-9A-Fa-f]{8}))\Z").match_at(name, 0)?;
    i128::from_str_radix(&st(&name[m[2]?..m[3]?]), 16).ok()
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(35..=65).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate: Text = normalized_integer_lines(&rights)?.join(&'\n');
    if !contains(&target, "sll $s1, $v0, 2") || !contains(&target, "addiu $s0, $s0, 124") || !contains(&candidate, "sll $s1, $v0, 4") {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_record)\b").search(&part.clean, 0).is_some() || re(r"\b__repair_record\b").search(header, 0).is_some() {
        return none;
    }
    part.end = end;
    let shp = shape(
        "s32 @offset; void *@seq; void *@player; @offset = @index * 0x184; @player = @offset + &@base; if (@check(@player) == 0) { @seq = @offset + (&@base + 0x7C); @load(@seq, *(&@data + @offset)); @set(@player, @seq); @play(@player); return; } @stop(@player); *(&@flags + @offset) = *(&@flags + @offset) | 2;",
        &[],
    );
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let head = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvoid\s+{}\s*\(\s*s32\s+{}\s*\)\s*$", esc(name), esc(&dg("index")))).search(head, 0).is_none() {
        return none;
    }
    let (base, data, flags) = (address(&dg("base")), address(&dg("data")), address(&dg("flags")));
    let Some(b) = base else { return none };
    if data != Some(b + 0x174) || flags != Some(b + 0x17C) {
        return none;
    }
    for k in ["base", "data", "flags"] {
        if re(&format!(r"\b{}\b", esc(&dg(k)))).search(header, 0).is_some() {
            return none;
        }
    }
    for k in ["base", "data", "flags"] {
        let mut hi = cs("%hi(");
        hi.extend(dg(k));
        hi.push(')');
        if find_text(&target, &hi, 0).is_none() || re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", esc(&dg(k)))).search(head, 0).is_none() {
            return none;
        }
    }
    for k in ["check", "load", "set", "play", "stop"] {
        let mut j = cs("jal ");
        j.extend(dg(k));
        if find_text(&target, &j, 0).is_none() {
            return none;
        }
    }
    let original = slice(source, part.opening + 1, part.end - 1);
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return none;
    }
    let decl = re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", esc(&dg("base")))).search(head, 0).unwrap();
    let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
    if slice(source, ds, de) != slice(head, ds, de) {
        return none;
    }
    let base_n = st(&dg("base"));
    let layout = format!("typedef struct {{ u8 player[0x7C]; u8 seq[0xF8]; s32 data; s32 pad178; s32 flags; s32 pad180; }} __repair_record;\nextern __repair_record {base_n}[];");
    let record = format!("{base_n}[{}]", st(&dg("index")));
    let text = format!(
        "\n    if ({}({record}.player) == 0) {{\n        {}({record}.seq, {record}.data);\n        {}({record}.player, {record}.seq);\n        {}({record}.player);\n    }} else {{\n        {}({record}.player);\n        {record}.flags |= 2;\n    }}\n",
        st(&dg("check")),
        st(&dg("load")),
        st(&dg("set")),
        st(&dg("play")),
        st(&dg("stop"))
    );
    Some(vec![("measured_indexed_record_layout".to_string(), edit(source, &[(ds, de, cs(&layout)), (part.opening + 1, part.end - 1, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indexed_record_layout.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
