//! ido_typed_loops.py: recover IDO typed loop cursors when m2c infers raw void pointers.
//! A Python exception inside `_instructions` / `normalized_integer_lines` (a non-ASCII digit) is `ni`.
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, re, slice};
use super::shared_default_drafts::instructions;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const RECIPROCAL: &str = "
    f32 *@src; f32 @value; s32 @index; void *@dst;
    @src = @source; @index = 0; @dst = @destination;
    do { @index += 1; @dst += 0x10; @value = 1.0f / *@src; @src += 0x10;
    M2C_FIELD(@dst, f32 *, -0x10) = @value;
    M2C_FIELD(@dst, f32 *, -0xC) = (f32) (1.0f / M2C_FIELD(@src, f32 *, -0xC));
    M2C_FIELD(@dst, f32 *, -8) = (f32) (1.0f / M2C_FIELD(@src, f32 *, -8));
    M2C_FIELD(@dst, f32 *, -4) = (f32) (1.0f / M2C_FIELD(@src, f32 *, -4)); } while (@index != 4);
";
const VISITOR: &str = "
    s32 @index; void **@object; void *@table; void *@cursor;
    @index = 0; @cursor = @base;
    if (M2C_FIELD(@base, s32 *, 0x120) > 0) {
    do { @object = M2C_FIELD(@cursor, void ***, 0x134); @table = *@object;
    M2C_FIELD(@table, M2C_UNK (**)(void *), 0xC)(M2C_FIELD(@table, s16 *, 8) + @object);
    @index += 1; @cursor += 4; } while (@index < M2C_FIELD(@base, s32 *, 0x120)); }
";
const RECORD: &str = "
    s32 @scale; s32 @index; u8 *@read; void *@dstoff; void *@srcoff; void *@write;
    M2C_FIELD(@dst, s32 *, 0) = (s32) (@tag & 0xFF);
    @index = 0; @write = @dst; @read = @text;
    do { @index += 1; @write += 1; M2C_FIELD(@write, s8 *, 4) = (s8) (*@read - 0x61); @read += 1; }
    while (@index != 3);
    @scale = 1 * 4; @srcoff = @src + @scale;
    M2C_FIELD(@dst, s32 *, 8) = (s32) M2C_FIELD(@src, s32 *, 4);
    @dstoff = @dst + @scale;
    M2C_FIELD(@dstoff, s32 *, 8) = (s32) M2C_FIELD(@srcoff, s32 *, 4);
    M2C_FIELD(@dstoff, s32 *, 0xC) = (s32) M2C_FIELD(@srcoff, s32 *, 8);
    M2C_FIELD(@dstoff, s32 *, 0x10) = (s32) M2C_FIELD(@srcoff, s32 *, 0xC);
    M2C_FIELD(@dstoff, s32 *, 0x14) = (s32) M2C_FIELD(@srcoff, s32 *, 0x10);
    M2C_FIELD(@dst, s8 *, 4) = 5; M2C_FIELD(@dst, s32 *, 0x1C) = (s32) M2C_FIELD(@src, s32 *, 0);
";

const T_RECIPROCAL: &str = "lui $at, (1065353216 >> 16)\nor $a2, $a0, $zero\nmtc1 $at, $fv0\naddiu $a0, $zero, 4\nor $v0, $zero, $zero\nor $v1, $a1, $zero\nlwc1 $ft0, 0($a2)\naddiu $v0, $v0, 1\naddiu $v1, $v1, 16\ndiv.s $ft1, $fv0, $ft0\naddiu $a2, $a2, 16\nswc1 $ft1, -16($v1)\nlwc1 $ft2, -12($a2)\ndiv.s $ft3, $fv0, $ft2\nswc1 $ft3, -12($v1)\nlwc1 $ft4, -8($a2)\ndiv.s $ft5, $fv0, $ft4\nswc1 $ft5, -8($v1)\nlwc1 $ft0, -4($a2)\ndiv.s $ft1, $fv0, $ft0\nbne $v0, $a0, @6\nswc1 $ft1, -4($v1)\njr $ra\nnop";
const T_VISITOR: &str = "addiu $sp, $sp, -40\nsw $ra, 36($sp)\nsw $s2, 32($sp)\nsw $s1, 28($sp)\nsw $s0, 24($sp)\nlw $t6, 288($a0)\nor $s2, $a0, $zero\nor $s0, $zero, $zero\nblez $t6, @22\nor $s1, $a0, $zero\nlw $v1, 308($s1)\nlw $v0, 0($v1)\nlw $t9, 12($v0)\nlh $t7, 8($v0)\njalr $t9\naddu $a0, $t7, $v1\nlw $t8, 288($s2)\naddiu $s0, $s0, 1\naddiu $s1, $s1, 4\nslt $at, $s0, $t8\nbnel $at, $zero, @11\nlw $v1, 308($s1)\nlw $ra, 36($sp)\nlw $s0, 24($sp)\nlw $s1, 28($sp)\nlw $s2, 32($sp)\njr $ra\naddiu $sp, $sp, 40";
const T_RECORD: &str = "andi $t6, $a1, 255\nsw $t6, 0($a0)\naddiu $a1, $zero, 3\nor $v0, $zero, $zero\nor $v1, $a0, $zero\nor $t0, $a2, $zero\nlbu $t7, 0($t0)\naddiu $v0, $v0, 1\naddiu $v1, $v1, 1\naddiu $t8, $t7, -97\nsb $t8, 4($v1)\nbne $v0, $a1, @6\naddiu $t0, $t0, 1\nlw $t9, 4($a3)\naddiu $v0, $zero, 1\nsll $v1, $v0, 2\naddu $a2, $a3, $v1\nsw $t9, 8($a0)\nlw $t1, 4($a2)\naddu $a1, $a0, $v1\naddiu $t5, $zero, 5\nsw $t1, 8($a1)\nlw $t2, 8($a2)\nsw $t2, 12($a1)\nlw $t3, 12($a2)\nsw $t3, 16($a1)\nlw $t4, 16($a2)\nsw $t4, 20($a1)\nsb $t5, 4($a0)\nlw $t6, 0($a3)\njr $ra\nsw $t6, 28($a0)";

struct Target {
    key: &'static str,
    family: &'static str,
    template: &'static str,
    params: &'static str,
    roles: &'static [&'static str],
}

fn targets() -> Vec<Target> {
    vec![
        Target { key: T_RECIPROCAL, family: "ido_reciprocal_matrix", template: RECIPROCAL, params: r"f32 \*(@I), void \*(@I)", roles: &["source", "destination"] },
        Target { key: T_VISITOR, family: "ido_typed_virtual_visitor", template: VISITOR, params: r"void \*(@I)", roles: &["base"] },
        Target { key: T_RECORD, family: "ido_typed_record_copy", template: RECORD, params: r"void \*(@I), s32 (@I), u8 \*(@I), void \*(@I)", roles: &["dst", "tag", "text", "src"] },
    ]
}

fn target(asm: &[char]) -> R<Option<usize>> {
    if asm.is_empty() || !contains(asm, "addiu") || !["bnel", "div.s", "lbu"].iter().any(|op| contains(asm, op)) {
        return Ok(None);
    }
    let (lines, labels) = instructions(asm)?;
    if ![24, 28, 32].contains(&lines.len()) {
        return Ok(None);
    }
    let mut rows: Vec<Text> = vec![];
    for row in normalized_integer_lines(&lines).ok_or(())? {
        let mut row = row;
        if ["bne ", "bnel ", "blez "].iter().any(|p| row.starts_with(&cs(p))) {
            let sep = cs(", ");
            let (op, label): (Text, Text) = match row.windows(2).rposition(|w| w == &sep[..]) {
                Some(p) => (row[..p].to_vec(), row[p + 2..].to_vec()),
                None => (vec![], row.clone()),
            };
            let Some(at) = labels.get(&label) else { return Ok(None) };
            row = op;
            row.extend(cs(&format!(", @{at}")));
        }
        rows.push(row);
    }
    let joined: Text = rows.join(&'\n');
    Ok(targets().iter().position(|t| joined == cs(t.key)))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(target(asm)?.is_some())
}

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, asm, header='')`. `Err`: Python would raise.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Vec<(Text, Text)>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if source.is_empty() || !contains(source, "M2C_FIELD(") || contains(&both, "_m2c_typed_") {
        return Ok(vec![]);
    }
    let Some(ti) = target(asm)? else { return Ok(vec![]) };
    let t = &targets()[ti];
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&c| c != 0) else { return Ok(vec![]) };
    let e = st(&escape(name));
    let params = t.params.replace("@I", IDENT);
    let Some(sig) = re(&format!(r"\bvoid\s+{e}\({params}\)\s*$")).search(slice(&part.clean, 0, part.opening), 0) else { return Ok(vec![]) };
    let mut ctx = header.to_vec();
    ctx.extend_from_slice(slice(&part.clean, 0, sig[0].unwrap()));
    if re(&format!(r"\b{e}\s*\(")).search(&ctx, 0).is_some() {
        return Ok(vec![]);
    }
    let rx = shape(t.template, &[]);
    let inner = words(slice(&part.clean, part.opening + 1, end - 1));
    let Some(m) = rx.match_at(&inner, 0) else { return Ok(vec![]) };
    for (i, role) in t.roles.iter().enumerate() {
        let k = rx.names[*role];
        if inner[m[2 * k].unwrap()..m[2 * k + 1].unwrap()] != part.clean[sig[2 * (i + 1)].unwrap()..sig[2 * (i + 1) + 1].unwrap()] {
            return Ok(vec![]);
        }
    }
    let gs: Vec<String> = (1..=t.roles.len()).map(|i| st(&part.clean[sig[2 * i].unwrap()..sig[2 * i + 1].unwrap()])).collect();
    let nm = st(name);
    let body = match t.family {
        "ido_reciprocal_matrix" => reciprocal(&nm, &gs[0], &gs[1]),
        "ido_typed_virtual_visitor" => visitor(&nm, &gs[0]),
        _ => record(&nm, &gs[0], &gs[1], &gs[2], &gs[3]),
    };
    Ok(vec![(cs(t.family), edit(source, &[(sig[0].unwrap(), end, cs(&body))]))])
}

fn reciprocal(name: &str, src: &str, dst: &str) -> String {
    format!(
        "void {name}(f32 *{src}, f32 *{dst}) {{
    int _m2c_typed_row, _m2c_typed_col;
    f32 *_m2c_typed_out, *_m2c_typed_in;

    for (_m2c_typed_row = 0, _m2c_typed_out = {dst}, _m2c_typed_in = {src}; _m2c_typed_row < 4; _m2c_typed_row++) {{
        for (_m2c_typed_col = 0; _m2c_typed_col < 4; _m2c_typed_col++) {{
            *_m2c_typed_out++ = 1.0f / (*_m2c_typed_in++);
        }}
    }}
}}"
    )
}

fn visitor(name: &str, base: &str) -> String {
    format!(
        "void {name}(s32 *{base}) {{
    s32 *_m2c_typed_cursor;
    s32 _m2c_typed_index;
    s32 _m2c_typed_offset;

    _m2c_typed_index = 0;
    _m2c_typed_cursor = {base};
    _m2c_typed_offset = 0x134;
    for (; _m2c_typed_index < {base}[0x120 / 4]; _m2c_typed_index++) {{
        s32 *_m2c_typed_object = (s32 *)_m2c_typed_cursor[_m2c_typed_offset / 4];
        s32 *_m2c_typed_table = (s32 *)((s32 *)_m2c_typed_cursor[_m2c_typed_offset / 4])[0];
        ((void (*)(s32))_m2c_typed_table[0xC / 4])(*((s16 *)((u8 *)_m2c_typed_table + 8)) + (s32)_m2c_typed_object);
        _m2c_typed_cursor++;
    }}
}}"
    )
}

fn record(name: &str, dst: &str, tag: &str, text: &str, src: &str) -> String {
    format!(
        "void {name}(s32 *{dst}, s32 {tag}, u8 *{text}, s32 *{src}) {{
    s32 _m2c_typed_count;
    s8 *_m2c_typed_out;
    u8 *_m2c_typed_in;
    s32 _m2c_typed_word;

    *{dst} = {tag} & 0xFF;
    for (_m2c_typed_count = 0, _m2c_typed_out = (s8 *){dst}, _m2c_typed_in = {text}; ;) {{
        _m2c_typed_count++;
        _m2c_typed_out++;
        _m2c_typed_out[4] = *_m2c_typed_in - 0x61;
        _m2c_typed_in++;
        if (_m2c_typed_count == 3) break;
    }}
    for (_m2c_typed_word = 0; _m2c_typed_word < 5; _m2c_typed_word++) {{
        {dst}[_m2c_typed_word + 2] = {src}[_m2c_typed_word + 1];
    }}
    *((s8 *){dst} + 4) = 5;
    {dst}[7] = {src}[0];
}}"
    )
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let t = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "ido_typed_loops.applies" => Some(applies(&t(a[0])).map_or("ni".into(), b)),
        "ido_typed_loops.variants" => {
            let header = a.get(3).map_or(vec![], |h| t(h));
            Some(variants(&text(a[0]), &text(a[1]), &t(a[2]), &header).map_or("ni".into(), |v| list(&v, |(f, x)| tuple(&[s(f), s(x)]))))
        }
        _ => None,
    }
}
