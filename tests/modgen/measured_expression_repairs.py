"""Generators for measured_expression_repairs.variants: the module's own test shapes (sign test, advanced halfword field, scaled
expression, staged negation, byte-lane merge, branch field update, common store, inline rounded shift, squared vector locals, and the
branch-shape cases that fall through to measured_branch_shapes), each mutated in its source and in its measured rows."""
from decomprepair import measured_expression_repairs as module

from . import common


def rows(a, b):
    return [(' ' if x == y else 'r', x, y) for x, y in zip(a.split('|'), b.split('|'), strict=True)]


CASES = []  # (source, header, rows)

S = 's32 f(void) { s32 status = *(volatile s32 *)0x8000; return (status & 0x80000000U) != 0; }'
CASES.append((S, '', rows('jr $ra|slti $v0, $v0, 0', 'jr $ra|srl $v0, $v0, 0x1f')))
H = 'extern u16 *p; typedef struct { u16 field_0; u8 pad[10]; u16 field_C; } R;'
S = 'void f(void) { again: p += 6; if (((R*)p)->field_C != 0) goto again; }'
CASES.append((S, H, rows('lhu $v1, 0xc($a1)|addiu $v0, $a1, 12', 'lhu $v1, 0x18($a1)|addiu $v0, $a1, 12')))
S = ('void f(u16 x) { s32 n; n = x & 0xFFFF; if (n) { s32 scaled = n * 5; '
     's32 base = M2C_FIELD(obj, s32 *, 0xC); scaled = (scaled << 2) - 0x14; save(base+scaled); } }')
T = 'sll $v0, $v1, 2|addu $v0, $v0, $v1|lw $v1, 0xc($a3)|sll $v0, $v0, 2|addiu $v0, $v0, -0x14|addu $v1, $v1, $v0'
P = 'sll $v0, $v1, 2|addu $v1, $v0, $v1|lw $v0, 0xc($a3)|sll $v1, $v1, 2|addiu $v1, $v1, -0x14|addu $v0, $v0, $v1'
CASES.append((S, '', rows(T, P)))
S = ('f32 f(f32 x) { f32 value; f32 neg; s32 n; n = read(); '
     'if (n) { neg = -x; if ((value = (f32) (n >> 1)) < neg) value = neg; } return value; }')
CASES.append((S, '', rows('|mtc1 $v0, $f2|nop|cvt.s.w $f2, $f2|neg.s $f0, $f4|c.lt.s $f2, $f0',
                           'neg.s $f0, $f4|mtc1 $v0, $f2|nop|cvt.s.w $f2, $f2||c.lt.s $f2, $f0')))
BYTE = '''
void f(void *out, u8 *input, s32 n) {
    u8 pixel;
    pixel = *(input + n);
    M2C_FIELD(out, s32 *, 4) = (s32) (((~pixel & 0xFF) << 0x10) | (pixel | 0xFF000000));
}
'''
code = ['lbu $a0, ($a0)', 'nor $v0, $zero, $a0', 'andi $v0, $v0, 0xff', 'sll $v0, $v0, 0x10', 'lui $v1, 0xff00', 'or $a0, $a0, $v1', 'or $v0, $v0, $a0', 'sw $v0, 4($a2)']
r = [(' ', i, i) for i in code]
r[5] = ('r', code[5], 'or $v0, $v0, $v1')
CASES.append((BYTE, '', r))
BF = '''
void f(void *obj) {
    s32 temp;
    if (flag) {
        if (ready) notify();
        temp = M2C_FIELD(obj, s32 *, 12) & ~4;
    } else {
        temp = M2C_FIELD(obj, s32 *, 12) | 4;
    }
    M2C_FIELD(obj, s32 *, 12) = temp;
}
'''
CASES.append((BF, '', rows('addiu $v1, $zero, -5|lw $v0, 12($a0)|j f+0x38|and $v0, $v0, $v1|lw $v0, 12($a0)|ori $v0, $v0, 4|jr $ra|sw $v0, 12($a0)',
                           'addiu $v0, $zero, -5|lw $v1, 12($a0)|j f+0x38|and $v0, $v1, $v0|lw $v0, 12($a0)|ori $v0, $v0, 4|jr $ra|sw $v0, 12($a0)')))
CS = '''
void f(void *obj) {
    s32 value;
    value = read();
    if (ready) {
        if (flag) {
            value = M2C_FIELD(obj, s32 *, 12) | 4;
        } else {
            value = M2C_FIELD(obj, s32 *, 12) & ~4;
        }
        M2C_FIELD(obj, s32 *, 12) = value;
        notify();
    } else {
        report(value);
    }
}
'''
CASES.append((CS, '', rows('addiu $v1, $zero, -5|lw $v0, 12($a0)|j f+0x30|ori $v0, $v0, 4|lw $v0, 12($a0)|and $v0, $v0, $v1|sw $v0, 12($a0)',
                           'addiu $v0, $zero, -5|lw $v0, 12($a0)|j f+0x30|ori $v1, $v0, 4|lw $v1, 12($a0)|and $v1, $v1, $v0|sw $v1, 12($a0)')))
INL = """\
f32 f(void) {
    s32 value;
    s32 adjusted;
    f32 result;
    value = read_input();
    if (value >= 0) {
        adjusted = value + 1;
    } else {
        adjusted = value - 1;
    }
    result = (f32)(adjusted >> 1);
    return result;
}
"""
body = ['bltzl $v0, 0xc', 'addiu $v0, $v0, -1', 'addiu $v0, $v0, 1', 'sra $v0, $v0, 1', 'mtc1 $v0, $f2', 'nop', 'cvt.s.w $f2, $f2']
d = [(' ', op, op) for op in body]
d.insert(4, ('o', '', 'neg.s $f0, $f4'))
d.append(('o', 'neg.s $f0, $f4', ''))
CASES.append((INL, '', d))
SQ = """\
void f(const void *a, const void *b) {
    f32 x;
    f32 y;
    f32 z;
    x = M2C_FIELD(a, const f32 *, 0) - M2C_FIELD(b, const f32 *, 0);
    y = M2C_FIELD(a, const f32 *, 4) - M2C_FIELD(b, const f32 *, 4);
    z = M2C_FIELD(a, const f32 *, 8) - M2C_FIELD(b, const f32 *, 8);
    use((x * x) + (y * y) + (z * z));
}
"""
CASES.append((SQ, '', [('r', 'sub.s $f4, $f4, $f2', 'sub.s $f2, $f2, $f4'), ('r', 'mul.s $f4, $f4, $f4', 'mul.s $f2, $f2, $f2')]))
# the fall-through cases of measured_branch_shapes
DIV = '''
s32 f(s32 channel, s32 mode, s32 divisor) {
    s32 value;
    value = read(channel);
    M2C_FIELD(state, s32 *, 8) = value;
    value = divisor & 0xFF;
    if (value != 0) {
        M2C_FIELD(state, s32 *, 12) = (s32) (255 / value);
    } else {
        M2C_FIELD(state, s32 *, 12) = 255;
    }
    return 0;
}
'''
pre, suf = 'sw $v1, 8($a3)|', '|nop|break 7|addiu $at, $zero, -1|'
CASES.append((DIV, '', rows(pre + 'andi $a2, $a2, 0xff|beqz $a2, 0x84|addiu $v0, $zero, 255|div $zero, $v0, $a2|bnez $a2, 0x58' + suf + 'bne $a2, $at, 0x70',
                            pre + 'andi $v1, $a2, 0xff|beqz $v1, 0x84|addiu $v0, $zero, 255|div $zero, $v0, $v1|bnez $v1, 0x58' + suf + 'bne $v1, $at, 0x70')))
CONST = """\
extern s16 enabled;
extern s8 setting;
void f(void) {
    s8 value;
    value = 3;
    if (enabled == 0) {
        value = 5;
    }
    setting = value;
}
"""
tg = ('lui $v0, %hi(enabled)|lh $v0, %lo(enabled)($v0)|bnez $v0, 0x14|addiu $v0, $zero, 3|addiu $v0, $zero, 5|lui $at, %hi(setting)|sb $v0, %lo(setting)($at)')
CASES.append((CONST, '', rows(tg, tg.replace('addiu $v0', 'addiu $v1').replace('sb $v0', 'sb $v1'))))

SRC_EDITS = [
    ("s32 status", "u32 status"), ("& 0x80000000U", "& 0x80000000"), ("!= 0;", "== 0;"), ("+= 6", "+= 7"), ("field_C", "field_0"), ("u16 field_0", "u8 field_0"), ("x & 0xFFFF", "x"), ("n * 5", "n * 6"), ("- 0x14", "- 0x15"),
    ("f32 neg", "volatile f32 neg"), ("<< 0x10", "<< 0x8"), ("4) = (s32)", "8) = (s32)"), ("    pixel =", "    keep(&pixel);\n    pixel ="), ("| 4;", "| 8;"), ("= temp;", "= temp;\n    record(temp);"), ("notify();", "notify(value);"),
    ("value = read()", "value = read(&value)"), ("s32 adjusted;", "u32 adjusted;"), ("return result;", "return result + adjusted;"), ("use((x * x)", "use((x * y)"), ("y = M2C_FIELD", "touch();\n    y = M2C_FIELD"), ("f32 x;", "f64 x;"),
    ("return 0;", "return divisor;"), ("255 / value", "256 / value"), ("setting = value;", "setting = value;\n    consume(value);"), ("setting = value;", "other = value;"), ("int", "long"), ("if (n)", "if (n > 0)"),
    ("goto again", "goto again2"), ("(R*)p", "(R*)q"), ("save(base+scaled)", "save(base)"), ("scaled << 2", "scaled << 3"), ("n = read();", "n = read(); n = 2;"), ("(f32) (n >> 1)", "(f32) (n >> 2)"),
    ("else {", "else { /* x */"), ("s32 value;", "s32 value; s32 other;"), ("M2C_FIELD(obj, s32 *, 12) & ~4", "M2C_FIELD(obj, s32 *, 12) & ~8"), ("(f32)(adjusted >> 1)", "(float)(adjusted >> 1)"),
]
ROW_EDITS = [
    ("0xc(", "0x10("), ("0x18(", "0x1c("), ("-0x14", "-0x15"), ("12($a0)", "16($a0)"), ("j f+0x38", "bnez $v0, 8"), ("srl $v0, $v0, 0x1f", "srl $v0, $v0, 0x1e"), ("slti $v0, $v0, 0", "slti $v0, $v0, 1"), ("neg.s $f0, $f4", "neg.s $f0, $f6"),
    ("$f2", "$f6"), ("$v0", "$v1"), ("sll", "srl"), ("lw ", "lh "), ("addiu $v0, $zero, 255", "addiu $v0, $zero, 254"), ("0x14", "0x18"), ("or $a0, $a0, $v1", "or $a0, $a0, $v0"), ("lbu $a0, ($a0)", "lbu $a1, ($a0)"),
    ("addiu $v1, $zero, -5", "addiu $v1, $zero, -9"), ("ori $v0, $v0, 4", "ori $v0, $v0, 8"), ("sub.s $f4, $f4, $f2", "add.s $f4, $f4, $f2"), ("mul.s", "div.s"), ("nop", "sll $zero, $zero, 0"),
]


def mutate_rows(rng, rws):
    rws = [list(x) for x in rws]
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        old, new = rng.choice(ROW_EDITS)
        k = rng.randrange(len(rws))
        col = rng.choice((1, 2))
        if old in rws[k][col]:
            rws[k][col] = rws[k][col].replace(old, new, 1)
            rws[k][0] = ' ' if rws[k][1] == rws[k][2] else 'r'
    if rng.random() < .05 and len(rws) > 1:
        del rws[rng.randrange(len(rws))]
    if rng.random() < .03:
        k = rng.randrange(len(rws))
        rws[k][0] = rng.choice(' ro')
    return [tuple(x) for x in rws]


def args(rng):
    src, header, rws = rng.choice(CASES)
    src = common.mutate(rng, src, SRC_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    hdr = header
    if rng.random() < .1:
        hdr = rng.choice(["", "#define value read_input()", "#define setting set_value()", "#define temp 1", "#define x 2"])
    return [src, "f" if rng.random() < .97 else "g", hdr, mutate_rows(rng, rws)]


FUNCTIONS = {"measured_expression_repairs.variants": args}
