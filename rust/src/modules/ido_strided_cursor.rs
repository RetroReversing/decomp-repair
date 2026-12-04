//! ido_strided_cursor.py: restore measured IDO loop cursors whose draft steps are expressed in bytes.
//! A Python exception inside `_instructions` / `normalized_integer_lines` (a non-ASCII digit) is `ni`.
use super::integer_repair_support::{edit, view};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{contains, re, slice};
use super::shared_default_drafts::instructions;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Halfwords,
    Words,
    Matrix,
}

const HALFWORDS: &str = "
    s32 @count; void *@cursor; @cursor = @base; @count = 0;
    do { @count += 4;
    M2C_FIELD(@cursor, s16 *, 2) = 0; M2C_FIELD(@cursor, s16 *, 4) = 0; M2C_FIELD(@cursor, s16 *, 6) = 0;
    @cursor += 8; M2C_FIELD(@cursor, s16 *, -8) = 0; } while (@count != 8);
";
const WORDS: &str = "
    s32 @count; void *@cursor;
    M2C_FIELD(@base, s8 *, 0x99) = 1; M2C_FIELD(@base, s32 *, 0x38) = 0; M2C_FIELD(@base, s32 *, 0x3C) = 0;
    @cursor = @base + 8; @count = 2;
    do { @count += 4; M2C_FIELD(@cursor, s32 *, 0x38) = 0; M2C_FIELD(@cursor, s32 *, 0x3C) = 0;
    M2C_FIELD(@cursor, s32 *, 0x40) = 0; M2C_FIELD(@cursor, s32 *, 0x44) = 0;
    @cursor += 0x10; } while (@count != 0xE);
";
const MATRIX: &str = "
    f32 *@from; f32 *@fromrow; f32 @value; s32 @row; s32 @column; void *@to; void *@torow;
    @row = 0; @torow = @destination; @fromrow = @source;
    do { @column = 0; @to = @torow; @from = @fromrow;
    @loop: @value = *@from; @column += 1; @to += 4; @from += 4; M2C_FIELD(@to, f32 *, -4) = @value;
    if (@column != 3) { goto @loop; }
    @row += 1; @torow += 0x10; @fromrow += 0x10; } while (@row != 3);
";

const SHAPES: [(&str, Shape, &str); 3] = [
    ("move $v1, $a0\naddiu $a0, $zero, 8\nmove $v0, $zero\naddiu $v0, $v0, 4\nsh $zero, 2($v1)\nsh $zero, 4($v1)\nsh $zero, 6($v1)\naddiu $v1, $v1, 8\nbne $v0, $a0, @3\nsh $zero, -8($v1)\njr $ra\nnop",
     Shape::Halfwords, "ido_unrolled_halfword_clear"),
    ("addiu $t6, $zero, 1\nsb $t6, 153($a0)\nsw $zero, 56($a0)\nsw $zero, 60($a0)\naddiu $v1, $a0, 8\naddiu $a0, $zero, 14\naddiu $v0, $zero, 2\naddiu $v0, $v0, 4\nsw $zero, 56($v1)\nsw $zero, 60($v1)\nsw $zero, 64($v1)\nsw $zero, 68($v1)\nbne $v0, $a0, @7\naddiu $v1, $v1, 16\njr $ra\nnop",
     Shape::Words, "ido_unrolled_word_clear"),
    ("move $v0, $zero\nmove $a2, $a1\nmove $a3, $a0\naddiu $t0, $zero, 3\nmove $v1, $zero\nmove $a0, $a2\nmove $a1, $a3\nlwc1 $ft0, 0($a1)\naddiu $v1, $v1, 1\naddiu $a0, $a0, 4\naddiu $a1, $a1, 4\nbne $v1, $t0, @7\nswc1 $ft0, -4($a0)\naddiu $v0, $v0, 1\naddiu $a2, $a2, 16\nbne $v0, $t0, @4\naddiu $a3, $a3, 16\njr $ra\nnop",
     Shape::Matrix, "ido_strided_float_copy"),
];

fn template(s: Shape) -> &'static str {
    match s {
        Shape::Halfwords => HALFWORDS,
        Shape::Words => WORDS,
        Shape::Matrix => MATRIX,
    }
}

fn target(asm: &[char]) -> R<Option<(Shape, &'static str)>> {
    if !contains(asm, "bne") || !["sh ", "sw ", "swc1"].iter().any(|op| contains(asm, op)) {
        return Ok(None);
    }
    let (lines, labels) = instructions(asm)?;
    if ![12, 16, 19].contains(&lines.len()) {
        return Ok(None);
    }
    let move_rx = re(r"^(?:or|addu) (\$\w+), (\$\w+), \$zero$");
    let mut result: Vec<Text> = vec![];
    for line in normalized_integer_lines(&lines).ok_or(())? {
        let mut line = line;
        if line.starts_with(&cs("bne ")) {
            let sep = cs(", ");
            let (operation, label): (Text, Text) = match line.windows(2).rposition(|w| w == &sep[..]) {
                Some(p) => (line[..p].to_vec(), line[p + 2..].to_vec()),
                None => (vec![], line.clone()),
            };
            let Some(at) = labels.get(&label) else { return Ok(None) };
            line = operation;
            line.extend(cs(&format!(", @{at}")));
        }
        if let Some(m) = move_rx.search(&line, 0) {
            let (a, b) = ((m[2].unwrap(), m[3].unwrap()), (m[4].unwrap(), m[5].unwrap()));
            let mut out = cs("move ");
            out.extend_from_slice(&line[a.0..a.1]);
            out.extend(cs(", "));
            out.extend_from_slice(&line[b.0..b.1]);
            line = out;
        }
        // `line.replace('$f4', '$ft0')`
        let (from, to) = (cs("$f4"), cs("$ft0"));
        let mut rep = vec![];
        let mut i = 0;
        while i < line.len() {
            if line[i..].starts_with(&from) {
                rep.extend_from_slice(&to);
                i += from.len();
            } else {
                rep.push(line[i]);
                i += 1;
            }
        }
        result.push(rep);
    }
    let joined: Text = result.join(&'\n');
    Ok(SHAPES.iter().find(|(k, _, _)| joined == cs(k)).map(|(_, s, f)| (*s, *f)))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(target(asm)?.is_some())
}

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

fn role(rx: &Regex, t: &[char], m: &[Option<usize>], name: &str) -> Text {
    let k = rx.names[name];
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Vec<(Text, Text)>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "M2C_FIELD(") {
        return Ok(vec![]);
    }
    let Some((shape_kind, family)) = target(asm)? else { return Ok(vec![]) };
    if contains(&both, "__m2c_step_") {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = (part.opening..part.end.min(part.clean.len())).rev().find(|&i| part.clean[i] == '}') else { return Err(()) };
    let e: String = escape(name).iter().collect();
    if shape_kind != Shape::Words && re(&format!(r"\b{e}\s*\(")).search(header, 0).is_some() {
        return Ok(vec![]);
    }
    let rx = shape(template(shape_kind), &[]);
    let inner = words(slice(&part.clean, part.opening + 1, end));
    let Some(m) = rx.match_at(&inner, 0) else { return Ok(vec![]) };
    let mut values: Vec<Text> = rx.names.values().map(|&k| inner[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()).collect();
    values.sort();
    values.dedup();
    if values.len() != rx.names.len() {
        return Ok(vec![]);
    }
    let r = |n: &str| role(&rx, &inner, &m, n);
    let st = |t: Text| -> String { t.iter().collect() };
    let params = if shape_kind == Shape::Matrix {
        format!("f32 *{}, void *{}", st(r("source")), st(r("destination")))
    } else {
        format!("void *{}", st(r("base")))
    };
    let nm: String = name.iter().collect();
    let sig = re(&format!(r"\bvoid\s+{e}\({}\)\s*$", st(escape(&cs(&params)))));
    let Some(sig) = sig.search(slice(&part.clean, 0, part.opening), 0) else { return Ok(vec![]) };
    let result = match shape_kind {
        Shape::Matrix => matrix(&nm, &st(r("source")), &st(r("destination")), &st(r("row")), &st(r("column"))),
        _ => clear(&nm, &st(r("base")), &st(r("count")), &st(r("cursor")), shape_kind == Shape::Halfwords),
    };
    Ok(vec![(cs(family), edit(source, &[(sig[0].unwrap(), end + 1, cs(&result))]))])
}

fn matrix(name: &str, src: &str, dst: &str, row: &str, col: &str) -> String {
    format!(
        "void {name}(float *{src}, float *{dst}) {{
    int {row} = 0, {col} = 0;
    float *__m2c_step_dest = {dst};
    float *__m2c_step_source = {src};
    do {{
        {col} = 0;
        {src} = __m2c_step_dest;
        {dst} = __m2c_step_source;
        do {{
            *{src} = *{dst};
            {col}++;
            {src}++;
            {dst}++;
        }} while ({col} != 3);
        {row}++;
        __m2c_step_dest += 4;
        __m2c_step_source += 4;
    }} while ({row} != 3);
}}"
    )
}

fn clear(name: &str, base: &str, count: &str, cursor: &str, halfwords: bool) -> String {
    if halfwords {
        return format!(
            "void {name}(short *{base}) {{
    int {count};
    short *{cursor};
    for ({count} = 0, {cursor} = {base}; {count} != 8;) {{
        {count} += 4;
        {cursor}[1] = 0;
        {cursor}[2] = 0;
        {cursor}[3] = 0;
        {cursor} += 4;
        {cursor}[-4] = 0;
    }}
}}"
        );
    }
    let stores: String = [56, 60, 64, 68].iter().map(|o| format!("        *(int *)({cursor} + {o}) = 0;\n")).collect();
    format!(
        "void {name}(void *{base}) {{
    int {count};
    char *{cursor};
    ((char *){base})[0x99] = 1;
    *(int *)((char *){base} + 0x38) = 0;
    *(int *)((char *){base} + 0x3C) = 0;
    {count} = 2; {cursor} = (char *){base} + 8; do {{
        {count} += 4;
{stores}        {cursor} += 16;
    }} while ({count} != 14);
}}"
    )
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let t = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "ido_strided_cursor.applies" => Some(applies(&t(a[0])).map_or("ni".into(), b)),
        "ido_strided_cursor.rewrite" => {
            let header = a.get(3).map_or(vec![], |h| t(h));
            Some(rewrite(&text(a[0]), &text(a[1]), &t(a[2]), &header).map_or("ni".into(), |v| list(&v, |(f, x)| tuple(&[s(f), s(x)]))))
        }
        _ => None,
    }
}
