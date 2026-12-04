//! ido_buffer_drafts.py: IDO's typed record indexing and unrolled loops restored (four fixed target schedules).
//! Complete: `Err(())` (answered `ni`) only where the Python raises (a non-ASCII digit after `$` in register names, or a hex
//! number `normalized_integer_lines` rejects).
use super::integer_repair_support::{edit, view};
use super::large_stack_drafts::shape_pattern;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, slice};
use super::shared_default_drafts::instructions;
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const T_QUEUE: &str = r####"
    s32 @next; s32 @state; s32 @ready;
    @state = M2C_FIELD(@base, s32 *, 0x54);
    if (@state != 0) { if (@state == 1) {
    @ready = M2C_FIELD(@base, s32 *, 0x58);
    if (@ready >= M2C_FIELD(@base, s32 *, 0x4C)) {
    M2C_FIELD(@base, s32 *, 0x4C) = @ready;
    M2C_FIELD(@base, s32 *, 0x48) = 0;
    M2C_FIELD(@base, s32 *, 0x40) = (s32) M2C_FIELD(@base, s32 *, 0x44);
    goto @join; } } } else { @join:
    *(@base + (M2C_FIELD(@base, s32 *, 0x40) * 4)) = M2C_FIELD(@base, s32 *, 0x5C);
    @next = M2C_FIELD(@base, s32 *, 0x40) + 1;
    M2C_FIELD(@base, s32 *, 0x40) = @next;
    M2C_FIELD(@base, s32 *, 0x40) = (s32) (@next & 0xF); }
    M2C_FIELD(@base, s32 *, 0x5C) = 0;
"####;
const T_FLOAT: &str = r####"
    s32 @count; void *@ps; void *@ss; void *@pd; void *@dd; void *@from; void *@to;
    @from = @src; @to = @dst; @count = 0;
    do { @ps = @from + 4;
    M2C_FIELD(@to, f32 *, 0) = (f32) M2C_FIELD(@from, f32 *, 0);
    @pd = @to + 4; @ss = @ps + 4;
    M2C_FIELD(@to, f32 *, 4) = (f32) M2C_FIELD(@from, f32 *, 4);
    @dd = @pd + 4;
    M2C_FIELD(@pd, f32 *, 4) = (f32) M2C_FIELD(@ps, f32 *, 4);
    @count += 4; @to = @dd + 4 + 4; @from = @ss + 4 + 4;
    M2C_FIELD(@dd, f32 *, 4) = (f32) M2C_FIELD(@ss, f32 *, 4); } while (@count != 0x10);
"####;
const T_WORDS: &str = r####"
    s32 *@srcone; s32 *@srcfour; s32 @remainder; s32 @scalar; s32 @first; s32 @bytes; s32 @pos;
    s32 @index; void *@dstone; void *@dstfour;
    M2C_FIELD(@base, s32 *, 0x1C) = @tag; M2C_FIELD(@base, s8 *, 4) = @count;
    @index = 0; if (@count > 0) {
    @remainder = @count & 3; if (@remainder != 0) {
    @bytes = 0 * 4; @dstone = @base + @bytes; @srcone = @src + @bytes;
    do { @scalar = *@srcone; @index += 1; @dstone += 4; @srcone += 4;
    M2C_FIELD(@dstone, s32 *, 4) = @scalar; } while (@remainder != @index);
    if (@index != @count) { goto @loop; } } else { @loop:
    @pos = @index * 4; @dstfour = @base + @pos; @srcfour = @src + @pos;
    do { @first = *@srcfour; @srcfour += 0x10; @dstfour += 0x10;
    M2C_FIELD(@dstfour, s32 *, -8) = @first;
    M2C_FIELD(@dstfour, s32 *, -4) = (s32) M2C_FIELD(@srcfour, s32 *, -0xC);
    M2C_FIELD(@dstfour, s32 *, 0) = (s32) M2C_FIELD(@srcfour, s32 *, -8);
    M2C_FIELD(@dstfour, s32 *, 4) = (s32) M2C_FIELD(@srcfour, s32 *, -4);
    } while (@srcfour != ((@count * 4) + @src)); } }
    M2C_FIELD(@base, s32 *, 0) = (s32) (M2C_FIELD(@base, s32 *, 0) | 0x80);
"####;
const T_CHECKSUM: &str = r####"
    s32 *@cursor; s32 @tail; s32 @length; s32 @last; s32 @one; s32 @chunk; s32 @value;
    s32 @total; s32 @index; void *@ptr; void *@third;
    @cursor = @src; @total = 0; @index = 0; @length = @count / 4;
    if (@length > 0) { @tail = @length & 3; if (@tail != 0) {
    do { @one = *@cursor; @index += 1; @cursor += 4; @total += @one; } while (@tail != @index);
    if (@index != @length) { goto @loop; } } else { do { @loop:
    @ptr = @cursor + 4; @third = @ptr + 4; @last = M2C_FIELD(@third, s32 *, 4); @index += 4;
    @chunk = @total + M2C_FIELD(@cursor, s32 *, 0) + M2C_FIELD(@cursor, s32 *, 4) + M2C_FIELD(@ptr, s32 *, 4);
    @cursor = @third + 4 + 4; @total = @chunk + @last; } while (@index != @length); } }
    @value = 0xF251F205 - @total; M2C_FIELD(@out, s32 *, 0) = @value;
    M2C_FIELD(@out, s32 *, 4) = (s32) (@key - (@value - @total));
"####;

const ASM_0: &str = r####"lw $v0, 84($a0)
addiu $at, $zero, 1
beql $v0, $zero, @16
lw $t9, 64($a0)
bne $v0, $at, @25
nop
lw $v0, 88($a0)
lw $t6, 76($a0)
slt $at, $v0, $t6
bnez $at, @25
nop
lw $t7, 68($a0)
sw $v0, 76($a0)
sw $zero, 72($a0)
sw $t7, 64($a0)
lw $t9, 64($a0)
lw $t8, 92($a0)
sll $t0, $t9, 2
addu $t1, $a0, $t0
sw $t8, 0($t1)
lw $t2, 64($a0)
addiu $t3, $t2, 1
sw $t3, 64($a0)
andi $t5, $t3, 15
sw $t5, 64($a0)
jr $ra
sw $zero, 92($a0)"####;
const ASM_1: &str = r####"or $v0, $a0, $zero
or $v1, $a1, $zero
or $a2, $zero, $zero
addiu $a3, $zero, 16
or $a1, $v0, $zero
lwc1 $ft0, 0($a1)
addiu $v0, $v0, 4
or $a0, $v1, $zero
or $a1, $v0, $zero
swc1 $ft0, 0($a0)
lwc1 $ft1, 0($a1)
addiu $v1, $v1, 4
or $a0, $v1, $zero
addiu $v0, $v0, 4
or $a1, $v0, $zero
swc1 $ft1, 0($a0)
lwc1 $ft2, 0($a1)
addiu $v1, $v1, 4
or $a0, $v1, $zero
addiu $v0, $v0, 4
or $a1, $v0, $zero
swc1 $ft2, 0($a0)
lwc1 $ft3, 0($a1)
addiu $v1, $v1, 4
or $a0, $v1, $zero
addiu $a2, $a2, 4
addiu $v1, $v1, 4
addiu $v0, $v0, 4
bne $a2, $a3, @4
swc1 $ft3, 0($a0)
jr $ra
nop"####;
const ASM_2: &str = r####"sw $a1, 28($a0)
sb $a3, 4($a0)
blez $a3, @33
or $v0, $zero, $zero
andi $t2, $a3, 3
beqz $t2, @17
or $t1, $t2, $zero
sll $v1, $zero, 2
addu $a1, $a0, $v1
addu $t0, $a2, $v1
lw $t6, 0($t0)
addiu $v0, $v0, 1
addiu $a1, $a1, 4
addiu $t0, $t0, 4
bne $t1, $v0, @10
sw $t6, 4($a1)
beq $v0, $a3, @33
sll $v1, $v0, 2
sll $t7, $a3, 2
addu $t1, $t7, $a2
addu $a1, $a0, $v1
addu $t0, $a2, $v1
lw $t8, 0($t0)
addiu $t0, $t0, 16
addiu $a1, $a1, 16
sw $t8, -8($a1)
lw $t9, -12($t0)
sw $t9, -4($a1)
lw $t3, -8($t0)
sw $t3, 0($a1)
lw $t4, -4($t0)
bne $t0, $t1, @22
sw $t4, 4($a1)
lw $t5, 0($a0)
ori $t6, $t5, 128
jr $ra
sw $t6, 0($a0)"####;
const ASM_3: &str = r####"sw $a0, 0($sp)
or $v0, $zero, $zero
or $v1, $zero, $zero
bgez $a2, @7
sra $t0, $a2, 2
addiu $at, $a2, 3
sra $t0, $at, 2
blez $t0, @37
lui $t2, (4065456645 >> 16)
andi $a0, $t0, 3
beqz $a0, @19
or $a2, $a0, $zero
or $a0, $a1, $zero
lw $t6, 0($a0)
addiu $v1, $v1, 1
addiu $a1, $a1, 4
bne $a2, $v1, @12
addu $v0, $v0, $t6
beq $v1, $t0, @37
or $a0, $a1, $zero
lw $t7, 0($a0)
addiu $a1, $a1, 4
or $a0, $a1, $zero
lw $t8, 0($a0)
addiu $a1, $a1, 4
or $a0, $a1, $zero
lw $t9, 0($a0)
addiu $a1, $a1, 4
or $a0, $a1, $zero
addu $v0, $v0, $t7
lw $t1, 0($a0)
addu $v0, $v0, $t8
addiu $v1, $v1, 4
addu $v0, $v0, $t9
addiu $a1, $a1, 4
bne $v1, $t0, @19
addu $v0, $v0, $t1
lw $t3, 0($sp)
ori $t2, $t2, (4065456645 & 65535)
subu $v1, $t2, $v0
sw $v1, 0($t3)
lw $t5, 0($sp)
subu $v0, $v1, $v0
subu $t4, $a3, $v0
jr $ra
sw $t4, 4($t5)"####;

struct Target { family: &'static str, template: &'static str, parameters: String, roles: &'static [&'static str] }

fn target_for(rows: &str) -> Option<Target> {
    match rows {
        ASM_0 => Some(Target { family: "ido_word_queue", template: T_QUEUE, parameters: PARAMS_0.to_string(), roles: &["base"] }),
        ASM_1 => Some(Target { family: "ido_linear_float_copy", template: T_FLOAT, parameters: PARAMS_1.to_string(), roles: &["src", "dst"] }),
        ASM_2 => Some(Target { family: "ido_tagged_word_copy", template: T_WORDS, parameters: PARAMS_2.to_string(), roles: &["base", "tag", "src", "count"] }),
        ASM_3 => Some(Target { family: "ido_word_checksum", template: T_CHECKSUM, parameters: PARAMS_3.to_string(), roles: &["out", "src", "count", "key"] }),
        _ => None,
    }
}

const PARAMS_0: &str = r####"void \*([A-Za-z_]\w*)"####;
const PARAMS_1: &str = r####"void \*([A-Za-z_]\w*), void \*([A-Za-z_]\w*)"####;
const PARAMS_2: &str = r####"void \*([A-Za-z_]\w*), s32 ([A-Za-z_]\w*), s32 ([A-Za-z_]\w*), s8 ([A-Za-z_]\w*)"####;
const PARAMS_3: &str = r####"void \*([A-Za-z_]\w*), s32 \*([A-Za-z_]\w*), s32 ([A-Za-z_]\w*), s32 ([A-Za-z_]\w*)"####;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_target(asm)`: the schedule's target, matching its instruction rows with branch labels as ordinals.
fn target(asm: &[char]) -> R<Option<Target>> {
    let has = |s: &str| st(asm).contains(s);
    if asm.is_empty() || !["beql", "bne", "bgez"].iter().any(|op| has(op)) {
        return Ok(None);
    }
    let (lines, labels) = instructions(asm)?;
    if ![27, 32, 37, 46].contains(&lines.len()) {
        return Ok(None);
    }
    let mut rows: Vec<String> = vec![];
    for row in normalized_integer_lines(&lines).ok_or(())? {
        let mut row = st(&row);
        if ["beq ", "beqz ", "beql ", "bne ", "bnez ", "blez ", "bgez "].iter().any(|p| row.starts_with(p)) {
            let Some(at) = row.rfind(", ") else { return Ok(None) };
            let (op, label) = (row[..at].to_string(), cs(&row[at + 2..]));
            let Some(n) = labels.get(&label) else { return Ok(None) };
            row = format!("{op}, @{n}");
        }
        rows.push(row);
    }
    Ok(target_for(&rows.join("\n")))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(target(asm)?.is_some())
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Vec<(Text, Text)>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if source.is_empty() || !st(source).contains("M2C_FIELD(") || st(&both).contains("_m2c_buffer_") {
        return Ok(vec![]);
    }
    let Some(t) = target(asm)? else { return Ok(vec![]) };
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Ok(vec![]) };
    let e: String = escape(name).iter().collect();
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\bvoid\s+{e}\({}\)\s*$", t.parameters)).search(head, 0) else { return Ok(vec![]) };
    let mut before = header.to_vec();
    before.extend_from_slice(slice(&part.clean, 0, sig[0].unwrap()));
    if re(&format!(r"\b{e}\s*\(")).search(&before, 0).is_some() {
        return Ok(vec![]);
    }
    let mut body: Vec<&[char]> = vec![];
    let inner = slice(&part.clean, part.opening + 1, end - 1);
    let words: Vec<char> = {
        let mut w = vec![];
        for x in inner.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()) {
            if !w.is_empty() {
                w.push(' ');
            }
            w.extend_from_slice(x);
        }
        w
    };
    body.push(&words);
    let pat = cs(&shape_pattern(t.template, &[]));
    let Some(draft) = fullmatch(&[&pat], 0, &words) else { return Ok(vec![]) };
    let rx = super::rx(&[&cs("(?:"), &pat, &cs(r")\Z")], 0);
    let mut roles: Vec<Text> = vec![];
    for r in t.roles {
        let k = *rx.names.get(*r).unwrap();
        roles.push(grp(&words, &draft, k).unwrap().to_vec());
    }
    let sigs: Vec<Text> = (1..=t.roles.len()).map(|k| grp(head, &sig, k).unwrap().to_vec()).collect();
    if roles != sigs {
        return Ok(vec![]);
    }
    let n = st(name);
    let g: Vec<String> = sigs.iter().map(|x| st(x)).collect();
    let text = match t.family {
        "ido_word_queue" => queue(&n, &g[0]),
        "ido_linear_float_copy" => floats(&n, &g[0], &g[1]),
        "ido_tagged_word_copy" => words_(&n, &g[0], &g[1], &g[2], &g[3]),
        _ => checksum(&n, &g[0], &g[1], &g[2], &g[3]),
    };
    Ok(vec![(cs(t.family), edit(source, &[(sig[0].unwrap(), end, cs(&text))]))])
}

fn queue(name: &str, base: &str) -> String {
    format!(
        "void {name}(s32 *{base}) {{
    s32 _m2c_buffer_state = {base}[0x54 / 4];
    if (_m2c_buffer_state != 0) {{
        if (_m2c_buffer_state != 1) goto _m2c_buffer_done;
        if ({base}[0x58 / 4] < {base}[0x4C / 4]) goto _m2c_buffer_done;
        {base}[0x4C / 4] = {base}[0x58 / 4];
        {base}[0x48 / 4] = 0;
        {base}[0x40 / 4] = {base}[0x44 / 4];
    }}
    {base}[{base}[0x40 / 4]] = {base}[0x5C / 4];
    {base}[0x40 / 4] = {base}[0x40 / 4] + 1;
    {base}[0x40 / 4] = {base}[0x40 / 4] & 15;
_m2c_buffer_done:
    {base}[0x5C / 4] = 0;
}}"
    )
}

fn floats(name: &str, src: &str, dst: &str) -> String {
    let copy = "        _m2c_buffer_q = _m2c_buffer_out; _m2c_buffer_p = _m2c_buffer_in; _m2c_buffer_in++; _m2c_buffer_out++; *_m2c_buffer_q = *_m2c_buffer_p; _m2c_buffer_i++;\n";
    let copy4 = copy.repeat(4);
    format!(
        "void {name}(f32 *{src}, f32 *{dst}) {{
    f32 *_m2c_buffer_in, *_m2c_buffer_out, *_m2c_buffer_p, *_m2c_buffer_q;
    s32 _m2c_buffer_i;
    _m2c_buffer_in = {src};
    _m2c_buffer_out = {dst};
    for (_m2c_buffer_i = 0; _m2c_buffer_i != 16;) {{
{copy4}    }}
}}"
    )
}

fn words_(name: &str, base: &str, tag: &str, src: &str, count: &str) -> String {
    format!(
        "void {name}(s8 *{base}, s32 {tag}, s32 {src}, s32 {count}) {{
    s32 _m2c_buffer_i;
    *(s32 *)({base} + 0x1C) = {tag};
    {base}[4] = {count};
    for (_m2c_buffer_i = 0; _m2c_buffer_i < {count}; _m2c_buffer_i++) {{
        ((s32 *)({base} + 8))[_m2c_buffer_i] = ((s32 *){src})[_m2c_buffer_i];
    }}
    *(s32 *){base} = *(s32 *){base} | 128;
}}"
    )
}

fn checksum(name: &str, out: &str, src: &str, count: &str, key: &str) -> String {
    format!(
        "void {name}(s32 *{out}, s32 *{src}, s32 {count}, s32 {key}) {{
    s32 _m2c_buffer_sum = 0;
    s32 _m2c_buffer_i = 0;
    s32 *_m2c_buffer_p;
    s32 _m2c_buffer_value;
    if ({count} / 4 > 0) {{
        do {{
            _m2c_buffer_p = {src};
            {src}++;
            _m2c_buffer_i++;
            _m2c_buffer_sum += *_m2c_buffer_p;
        }} while (_m2c_buffer_i != {count} / 4);
    }}
    _m2c_buffer_value = 0xF251F205 - _m2c_buffer_sum;
    {out}[0] = _m2c_buffer_value;
    _m2c_buffer_sum = _m2c_buffer_value - _m2c_buffer_sum;
    {out}[1] = {key} - _m2c_buffer_sum;
}}"
    )
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "ido_buffer_drafts.applies" => Some(applies(&asm(a[0])).map_or("ni".into(), b)),
        "ido_buffer_drafts.variants" => {
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(variants(&text(a[0]), &text(a[1]), &asm(a[2]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
