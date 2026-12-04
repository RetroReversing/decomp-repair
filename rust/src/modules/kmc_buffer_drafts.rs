//! kmc_buffer_drafts.py: typed KMC buffer walks and address-table storage.
//!
//! `None` / `ni` (keep the Python): `abi_register_names` or `normalized_integer_lines` hand over, or a matched number does not
//! fit an `i128`.
use super::escape;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, py_int, re, re_m, span, Edit};
use super::shared_default_drafts::instructions;
use super::wave6m_util::*;

type R<T> = Result<T, ()>;

const HALF: &str = r#"andi \$a0, \$a0, 65535
sll \$v0, \$a0, 1
addu \$v0, \$v0, \$a0
sll \$v0, \$v0, 3
addu \$v0, \$v0, \$a0
sll \$v0, \$v0, 2
lui \$at, %hi\((\w+)\)
addu \$at, \$at, \$v0
sw \$a1, %lo\(\1\)\(\$at\)
addu \$t0, \$zero, \$zero
andi \$a2, \$a2, 255
lui \$v0, %hi\((\w+)\)
addiu \$v0, \$v0, %lo\(\2\)
sll \$a2, \$a2, 2
addu \$a2, \$a2, \$v0
andi \$a3, \$a3, 255
sll \$a3, \$a3, 2
sll \$v1, \$t0, 1
addu \$a0, \$v1, \$a1
lw \$v0, 0\(\$a2\)
addu \$v0, \$a3, \$v0
lw \$v0, 0\(\$v0\)
addu \$v1, \$v1, \$v0
lhu \$v0, 0\(\$v1\)
sh \$v0, 0\(\$a0\)
addiu \$t0, \$t0, 1
slti \$v0, \$t0, 16
bnel \$v0, \$zero, @18
sll \$v1, \$t0, 1
jr \$ra
nop"#;
const BANK: &str = r#"addiu \$sp, \$sp, -48
sw \$s2, 32\(\$sp\)
addu \$s2, \$a0, \$zero
sw \$s3, 36\(\$sp\)
addu \$s3, \$s2, \$zero
sw \$ra, 44\(\$sp\)
sw \$s4, 40\(\$sp\)
sw \$s1, 28\(\$sp\)
sw \$s0, 24\(\$sp\)
lh \$v1, 0\(\$s2\)
addiu \$v0, \$zero, (\d+)
bne \$v1, \$v0, @29
addu \$s4, \$a1, \$zero
lh \$v0, 2\(\$s2\)
blez \$v0, @29
addu \$s1, \$zero, \$zero
addu \$s0, \$s2, \$zero
lw \$v0, 4\(\$s0\)
addu \$a0, \$v0, \$s3
beqz \$a0, @24
sw \$a0, 4\(\$s0\)
addu \$a1, \$s3, \$zero
jal (\w+)
addu \$a2, \$s4, \$zero
lh \$v0, 2\(\$s2\)
addiu \$s1, \$s1, 1
slt \$v0, \$s1, \$v0
bnez \$v0, @17
addiu \$s0, \$s0, 4
lw \$ra, 44\(\$sp\)
lw \$s4, 40\(\$sp\)
lw \$s3, 36\(\$sp\)
lw \$s2, 32\(\$sp\)
lw \$s1, 28\(\$sp\)
lw \$s0, 24\(\$sp\)
jr \$ra
addiu \$sp, \$sp, 48"#;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(PartialEq)]
enum Family {
    Half,
    Bank,
}

fn family_name(f: &Family) -> &'static str {
    match f {
        Family::Half => "kmc_nested_halfword_table",
        Family::Bank => "kmc_typed_relocation_walk",
    }
}

/// `_target(asm)`: the family, the joined rows and the match groups.
fn target(asm: &[char]) -> R<Option<(Family, Text, Vec<Option<usize>>)>> {
    if asm.is_empty() || (!contains(asm, "lhu") && !contains(asm, "jal")) {
        return Ok(None);
    }
    let (lines, labels) = instructions(asm)?;
    if lines.len() != 31 && lines.len() != 37 {
        return Ok(None);
    }
    let mut rows: Vec<Text> = vec![];
    for row in normalized_integer_lines(&lines).ok_or(())? {
        let mut row = row;
        if ["beqz ", "bne ", "bnez ", "bnel ", "blez "].iter().any(|p| row.starts_with(&chars(p))) {
            let sep = chars(", ");
            let (op, label): (Text, Text) = match row.windows(2).rposition(|w| w == sep.as_slice()) {
                Some(i) => (row[..i].to_vec(), row[i + 2..].to_vec()),
                None => (vec![], row.clone()),
            };
            let Some(at) = labels.get(&label) else { return Ok(None) };
            row = cat(&[&op, &chars(&format!(", @{at}"))]);
        }
        rows.push(row);
    }
    let text = join_lines(&rows);
    for (family, pattern) in [(Family::Half, HALF), (Family::Bank, BANK)] {
        if let Some(m) = re(&format!(r"(?:{pattern})\Z")).match_at(&text, 0) {
            return Ok(Some((family, text, m)));
        }
    }
    Ok(None)
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    target(asm).ok().map(|t| t.is_some())
}

/// `variants(source, name, asm, header='')`: `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let both = cat(&[source, header]);
    if source.is_empty() || contains(&both, "_m2c_buffer_") {
        return Some(vec![]);
    }
    let Some((family, text, m)) = target(asm).ok()? else { return Some(vec![]) };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    let head = &part.clean[..part.opening];
    let body = squeeze_ws(&part.clean[(part.opening + 1).min(end - 1)..end - 1]);
    let changes = match family {
        Family::Half => halfwords(name, head, &body, end, header, &text, &m),
        Family::Bank => bank(name, head, &body, end, header, &text, &m),
    };
    let changes = changes.ok()?;
    match changes {
        Some(c) if !c.is_empty() => Some(vec![(family_name(&family).to_string(), edit(source, &c))]),
        _ => Some(vec![]),
    }
}

fn halfwords(name: &[char], head: &[char], body: &[char], end: usize, header: &[char], text: &[char], m: &[Option<usize>]) -> R<Option<Vec<Edit>>> {
    let nm = s(&escape(name));
    let sig_re = re(&format!(r"\bvoid\s+{nm}\(s32 ({IDENT}), s32 ({IDENT}), s32 ({IDENT}), s32 ({IDENT})\)\s*$"));
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let sig_start = span(&sig, 0).0;
    let before = cat(&[header, &head[..sig_start]]);
    if re(&format!(r"\b{nm}\s*\(")).search(&before, 0).is_some() {
        return Ok(None);
    }
    let g = |k: usize| s(group(head, &sig, k));
    let (mode, out, page, entry) = (g(1), g(2), g(3), g(4));
    let (buffers, pages) = (s(group(text, m, 1)), s(group(text, m, 2)));
    let code_p = format!(
        r"s32 ({IDENT}); s32 ({IDENT}); \*\(&{buffers} \+ \(\({mode} & 0xFFFF\) \* 0x64\)\) = {out}; \2 = 0; do \{{ \1 = \2 \* 2; \*\(\1 \+ {out}\) = \*\(\1 \+ \*\(\(\({entry} & 0xFF\) \* 4\) \+ \*\(\(\({page} & 0xFF\) \* 4\) \+ &{pages}\)\)\); \2 \+= 1; \}} while \(\2 < 0x10\);"
    );
    let Some(code) = re(&format!(r"(?:{code_p})\Z")).match_at(body, 0) else { return Ok(None) };
    if re(&format!(r"\b(?:{buffers}|{pages})\b")).search(header, 0).is_some() {
        return Ok(None);
    }
    let mut changes: Vec<Edit> = vec![];
    for (symbol, kind) in [(&buffers, "u8"), (&pages, "void *")] {
        let Some(stub) = re_m(&format!(r"^extern M2C_UNK {symbol};[ \t]*$")).search(head, 0) else { return Ok(None) };
        let (a, b) = span(&stub, 0);
        changes.push((a, b, chars(&format!("extern {kind} {symbol}[];"))));
    }
    let i = s(group(body, &code, 2));
    let rewritten = format!(
        "void {nm_}(s32 {mode}, u16 *{out}, s32 {page}, s32 {entry}) {{\n    s32 {i};\n    *(u16 **)&{buffers}[({mode} & 0xFFFF) * 100] = {out};\n    {i} = 0;\n    do {{\n        {out}[{i}] = ((u16 *)((void **){pages}[{page} & 255])[{entry} & 255])[{i}];\n        {i} += 1;\n    }} while ({i} < 16);\n}}",
        nm_ = s(name)
    );
    changes.push((sig_start, end, chars(&rewritten)));
    Ok(Some(changes))
}

fn bank(name: &[char], head: &[char], body: &[char], end: usize, header: &[char], text: &[char], m: &[Option<usize>]) -> R<Option<Vec<Edit>>> {
    let nm = s(&escape(name));
    let sig_re = re(&format!(r"\bvoid\s+{nm}\(void \*({IDENT}), M2C_UNK ({IDENT})\)\s*$"));
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let sig_start = span(&sig, 0).0;
    let before = cat(&[header, &head[..sig_start]]);
    if re(&format!(r"\b{nm}\s*\(")).search(&before, 0).is_some() {
        return Ok(None);
    }
    let (arg, ident) = (s(group(head, &sig, 1)), s(group(head, &sig, 2)));
    let call = s(group(text, m, 2));
    let code_p = format!(
        r"s32 ({IDENT}); void \*({IDENT}); void \*({IDENT}); if \(M2C_FIELD\({arg}, s16 \*, 0\) == ({NUMBER})\) \{{ \1 = 0; if \(M2C_FIELD\({arg}, s16 \*, 2\) > 0\) \{{ \3 = {arg}; do \{{ \2 = M2C_FIELD\(\3, void \*\*, 4\) \+ {arg}; M2C_FIELD\(\3, void \*\*, 4\) = \2; if \(\2 != NULL\) \{{ {call}\(\2, {arg}, {ident}\); \}} \1 \+= 1; \3 \+= 4; \}} while \(\1 < M2C_FIELD\({arg}, s16 \*, 2\)\); \}} \}}"
    );
    let Some(code) = re(&format!(r"(?:{code_p})\Z")).match_at(body, 0) else { return Ok(None) };
    let tag_t = group(body, &code, 4);
    let want = py_int(group(text, m, 1), 10).ok_or(())?;
    if integer(tag_t).ok_or(())? != want {
        return Ok(None);
    }
    let Some(stub) = re_m(&format!(r"^M2C_UNK {call}\(void \*, void \*, M2C_UNK\);[^\n]*")).search(head, 0) else { return Ok(None) };
    if re(&format!(r"\b{call}\s*\(")).search(header, 0).is_some() {
        return Ok(None);
    }
    let tag = s(tag_t);
    let rewritten = format!(
        "typedef struct {{ s16 tag; s16 count; u32 slots[1]; }} _m2c_buffer_banks;\nvoid {nm_}(_m2c_buffer_banks *{arg}, s32 {ident}) {{\n    _m2c_buffer_banks *_m2c_buffer_obj;\n    u32 _m2c_buffer_base;\n    s32 _m2c_buffer_table;\n    s32 _m2c_buffer_i;\n    _m2c_buffer_obj = {arg};\n    _m2c_buffer_base = (u32){arg};\n    _m2c_buffer_table = {ident};\n    if (_m2c_buffer_obj->tag == {tag}) {{\n        for (_m2c_buffer_i = 0; _m2c_buffer_i < _m2c_buffer_obj->count; _m2c_buffer_i++) {{\n            _m2c_buffer_obj->slots[_m2c_buffer_i] += _m2c_buffer_base;\n            if (_m2c_buffer_obj->slots[_m2c_buffer_i] != 0) {{\n                {call}((void *)_m2c_buffer_obj->slots[_m2c_buffer_i], _m2c_buffer_base, _m2c_buffer_table);\n            }}\n        }}\n    }}\n}}",
        nm_ = s(name)
    );
    let (a, b) = span(&stub, 0);
    Ok(Some(vec![(a, b, chars(&format!("extern void {call}(void *, u32, s32);"))), (sig_start, end, chars(&rewritten))]))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kmc_buffer_drafts.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "kmc_buffer_drafts.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&chars(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
