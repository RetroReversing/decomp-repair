"""Generators for measured_kmc_addresses (tests/module_diff.py): the traces and sources of tests/test_measured_kmc_addresses.py
(address index, inline sum, float normalization, forwarded record argument, member byte adds) with mutations."""
from decomprepair import measured_kmc_addresses as repair

from .common import mutate

INDEX_TRACE = """lui $v1, %hi(state)
lw $v1, %lo(state)($v1)
andi $a0, $a0, 255
sll $v0, $a0, 1
addu $v0, $v0, $a0
sll $v0, $v0, 3
addu $v1, $v1, $v0
lw $v0, 96($v1)
xori $v0, $v0, 2
jr $ra
sltiu $v0, $v0, 1"""
INDEX_SRC = """
extern s32 state;
s32 ready(s32 port) {
    return M2C_FIELD((state + ((port & 0xFF) * 24)), s32 *, 96) == 2;
}
"""
INDEX_EDITS = [("* 24", "* 4"), ("extern s32 state;", "extern s8 *state;"), ("96)", "0x60)"), ("== 2", "== 3"), ("& 0xFF", "& 255"), ("port", "p"), ("s32 ready", "void ready"),
               ("extern s32 state;", "extern s32 state; /* c */"), ("state +", "state2 +"), ("return", "return 1 ||")]
INDEX_TRACE_EDITS = [("96(", "0x60("), ("xori $v0, $v0, 2", "xori $v0, $v0, 0x2"), ("state", "other"), ("sll $v0, $v0, 3", "sll $v0, $v0, 2"), ("lw $v0, 96", "lw $v0, 100")]

_INL = repair._INLINE.pattern.replace(r'\n', '\n').replace('\\', '')
for _k, _g, _v in (('base', '[A-Za-z_]w*', 'ctx'), ('left', 'd+', '16'), ('right', 'd+', '14'), ('extra', 'd+', '52'), ('bias', 'd+', '20'), ('call', '[A-Za-z_]w*', 'work')):
    _INL = _INL.replace(f'(?P<{_k}>{_g})', _v).replace(f'(?P={_k})', _v)
INLINE_SRC = """
s32 f(s32 index) {
    s32 offset;
    offset = (s32) (index << 16) >> 14;
    work(M2C_FIELD(ctx, s32 *, 52) + (offset + 20));
    return M2C_FIELD((offset + M2C_FIELD(ctx, s32 *, 52)), s32 *, 20);
}
"""
INLINE_EDITS = [("offset + 20", "offset + 24"), ("<< 16", "<< 0x10"), (">> 14", ">> 0xE"), ("52", "0x34"), ("work(", "other("), ("index", "i"), ("s32 offset;", "s32 offset; s32 q;"),
                ("s32 f(", "static inline s32 g(void);\ns32 f("), ("return", "return 0 +")]
INLINE_TRACE_EDITS = [("52", "56"), ("sll $s0, $a0, 16", "sll $s0, $a0, 15"), ("work", "run"), ("jr $ra", "jr $ra")]

_FWD = repair._FORWARD.pattern.replace(r'\n', '\n').replace('\\', '').replace('(?P<flag>d+)', '13').replace('(?P=flag)', '13')
_FWD = _FWD.replace('(?P<call>[A-Za-z_]w*)', 'patch').replace('bnez $v0, @', 'bnez $v0, .Ldone')
FORWARD_SRC = """
M2C_UNK patch(s32, s32, void *); /* extern */
void f(void *rec, s32 base) {
    s32 addr;
    if (M2C_FIELD(rec, u8 *, 13) == 0) {
        M2C_FIELD(rec, u8 *, 13) = 1U;
        M2C_FIELD(rec, s32 *, 0) = (s32) (M2C_FIELD(rec, s32 *, 0) + base);
        M2C_FIELD(rec, s32 *, 4) = (s32) (M2C_FIELD(rec, s32 *, 4) + base);
        addr = M2C_FIELD(rec, s32 *, 8) + base;
        M2C_FIELD(rec, s32 *, 8) = addr;
        patch(addr, base, rec);
    }
}
"""
FORWARD_EDITS = [("13", "0xD"), ("13", "14"), ("patch(addr", "other(addr"), ("rec", "obj"), ("base", "b"), ("addr", "p"), ("M2C_UNK patch(s32, s32, void *);", "M2C_UNK patch(s32, s32, s32);"),
                 ("void f(", "void patch2(void);\nvoid f("), ("U;", "U; /* x */"), ("s32 addr;", "s32 addr; s32 q;")]
FORWARD_TRACE_EDITS = [("13", "12"), ("patch", "other"), ("sw $a0, 8($a3)", "sw $a0, 12($a3)")]

NORM_SRC = """
f32 f(void *in, void *out) {
    f32 x; f32 y; f32 z; f32 length;
    x = M2C_FIELD(in, f32 *, 0);
    y = M2C_FIELD(in, f32 *, 4);
    z = M2C_FIELD(in, f32 *, 8);
    length = sqrtf((x * x) + (y * y) + (z * z));
    if (length == 0.0f) { length = 1.0f; }
    M2C_FIELD(out, f32 *, 0) = (f32) (x / length);
    M2C_FIELD(out, f32 *, 4) = (f32) (M2C_FIELD(in, f32 *, 4) / length);
    M2C_FIELD(out, f32 *, 8) = (f32) (M2C_FIELD(in, f32 *, 8) / length);
    return length;
}
"""
NORM_EDITS = [("in", "src"), ("out", "dst"), ("sqrtf", "sqrt"), ("f32 f(", "f32 g(void);\nf32 f("), ("length == 0.0f", "length == 0.0"), ("return length", "return 0"), ("void *out", "void *in")]
NORM_TRACE = repair._NORMALIZE_TARGET.replace('bc1fl @', 'bc1fl .Lstore')
NORM_TRACE_EDITS = [("16256", "16257"), ("sqrt.s", "abs.s"), ("lwc1 $f6, ($a0)", "lwc1 $f6, 0($a0)")]

MEMBER_SRC = """typedef struct { float *points; } Points;
void f(Points *model) {
    s32 offset;
    offset = 0;
    use(offset + ((char *) model->points));
    use(offset + ((char *) model->points));
}
"""
MEMBER_EDITS = [("s32 offset;", "volatile s32 offset;"), ("s32 offset;", "u32 offset;"), ("float *points;", "float *other;"), ("model->points));\n}", "model->points));\n    use(offset + ((char *) model->points));\n}"),
                ("offset + ((char *) model->points));\n}", "offset + ((char *) model->pts));\n}"), ("use(offset", "use(off2"), ("offset = 0;", "offset = 0; /* c */"), ("((char *) model->points)", "((char *) model->points) /* x */"),
                ("typedef", "#define u32 int\ntypedef"), ("f(Points", "f(const Points")]

SWAPPED = ('r', 'addu $v0, $a1, $v0', 'addu $v0, $v0, $a1')
MARKS = ["r", "r", "r", "i", "o", "r"]


def rows_of(rng, trace, change=None):
    lines = trace.splitlines()
    pick = rng.randrange(len(lines)) if change is None else change
    out = [('r', line, 'different operand') if i == pick else (' ', line, line) for i, line in enumerate(lines)]
    if rng.random() < .1:
        out.insert(rng.randint(0, len(out)), ('o', '', 'andi $a0, $a0, 255'))
    if rng.random() < .07:
        out.pop(rng.randrange(len(out)))
    if rng.random() < .05:
        out = [(' ', a, b) for _, a, b in out]
    return out


def args(rng):
    k = rng.random()
    flags = rng.choice([[], [], ["-ffast-math"], ["-ffast-math"], ["-ffast-math", "-fno-fast-math"], ["-mgp32"], ["-mgp32", "-mgp64"], ["-O2"]])
    header = rng.choice(["", "", "", "extern s32 state;", "void f(void *, s32);", "#define inline 1", "__repair_address_x"])
    if k < .2:
        trace = mutate(rng, INDEX_TRACE, INDEX_TRACE_EDITS, rounds=(0, 0, 0, 1))
        return [mutate(rng, INDEX_SRC, INDEX_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["ready"] * 9 + ["x"]), header, rows_of(rng, trace, 0), flags]
    if k < .4:
        trace = mutate(rng, _INL, INLINE_TRACE_EDITS, rounds=(0, 0, 0, 1))
        return [mutate(rng, INLINE_SRC, INLINE_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["f"] * 9 + ["x"]), header, rows_of(rng, trace, 9), flags]
    if k < .6:
        trace = mutate(rng, _FWD, FORWARD_TRACE_EDITS, rounds=(0, 0, 0, 1))
        return [mutate(rng, FORWARD_SRC, FORWARD_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["f"] * 9 + ["x"]), header, rows_of(rng, trace), flags]
    if k < .8:
        trace = mutate(rng, NORM_TRACE, NORM_TRACE_EDITS, rounds=(0, 0, 0, 1))
        return [mutate(rng, NORM_SRC, NORM_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["f"] * 9 + ["x"]), header, rows_of(rng, trace, 2), flags or ["-ffast-math"]]
    rows = [SWAPPED, (' ', 'lwc1 $f0, ($v0)', 'lwc1 $f0, ($v0)'), SWAPPED]
    if rng.random() < .4:
        rows.append(rng.choice([SWAPPED, ('r', 'addu $v1, $a1, $v1', 'addu $v1, $v1, $a1'), ('r', 'addu $v0, $v0, $v0', 'addu $v0, $v0, $v0'), ('i', 'nop', 'nop')]))
    if rng.random() < .2:
        rows = rows[:-1]
    return [mutate(rng, MEMBER_SRC, MEMBER_EDITS, rounds=(0, 0, 1, 1)), "f", header, rows, rng.choice([["-mgp32"], ["-mgp32"], ["-mgp64"], ["-mgp32", "-mabi=n32"], []])]


FUNCTIONS = {"measured_kmc_addresses.variants": args}
