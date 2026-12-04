"""Generators for compile_error_repairs: compiler logs, m2c-shaped lines with the diagnostic's message, and compact()."""
from . import common

LINES = [
    "    x = a + b;", "    x = (void **)a + (void *)b;", "    x = &func_80001000 + 8;", "    x = *(a + b);",
    "    y = *(a + b) << 8;", "    z = *a;", "    z = *(s32 *)a + *b;", "    x = ~a;", "    x = ~(a + 1);",
    "    (*(table + idx))(arg);", "    *(table + idx)(arg, 2);", "    *(s32 *)(addr)(1);", "    f(a, b);", "    g(x, &y, 3);",
    "    x = (f32) p;", "    x = (f64)(s32)p + (f32) q;", "    x = base[&D_80000000] | table[i][j] | (&sp18)[var_a2];",
    "    x = base[3] + base[(s32)(k)];", "    x = M2C_FIELD(a, u16 *, 6);", "    x = (f32)(s32)&q;", "    x = (u8 *) f;",
    "    x += p;", "    x -= (s32) p;", "    x = a * 4 - b;", "    x = a < b;", "    x = a << (b + c);", "    x = a == b || c != d;",
    "    *p += q;", "    x = -a + &b;", "    x = a[1][2] + b[3];", "    x = (M2C_FIELD(a, s32 *, 4)) + 1; /* note + */",
    "    x = h(f(a), g(b)) + m[2];", "    x = 'c' + \"s\" + 0x10U;", "    #define F(e, t, o) (*(t)((s8 *)(e) + (o)))(x)",
    "    M2C_UNK (**fp)(void *, void *) = tbl; (*fp)(a, b);", "    x = (*fp)(a, b);", "    return f(a) + 1;",
]
MESSAGES = [
    "invalid operands to binary +", "invalid operands to binary -", "invalid operands to binary *", "invalid operands to binary <",
    "invalid operands to binary <<", "invalid operands to binary ==", "invalid operands to binary +=", "invalid operands to binary &",
    "invalid type argument of `unary *'", "wrong type argument to bit-complement", "called object is not a function",
    "void value not ignored as it ought to be", "invalid use of void expression", "arithmetic on pointer to an incomplete type",
    "pointer value used where a floating point value was expected", "array subscript is not an integer",
    "ido: pointer cast to a float", "ido: float cast to a pointer", "too few arguments to function", "too many arguments to function `g'",
    "too few arguments to function `f'", "incompatible type for argument 1 of `f'", "incompatible type for argument 2 of `f'",
    "incompatible type for argument 1 of `g'", "something else",
]
HEADS = ["void f(u8 *a, s32 b);", "s32 g(void *p, s16 q);", "void h(void);", "void M2C_UNK_t(u8 *a);", "extern void *table;"]


def source(rng):
    lines = []
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(HEADS))
    lines.append(rng.choice(["void func(s32 *a, f32 b) {", "s32 f(u8 *a, s32 b) {", "s32 g(void *p, s16 q) {"]))
    if rng.random() < 0.5:
        lines.append(f"    {rng.choice(['f32', 's16', 'u16', 's32'])} x;")
    if rng.random() < 0.3:
        lines.append("    /* comment */")
    for _ in range(rng.randint(1, 5)):
        lines.append(rng.choice(LINES))
    lines.append("}")
    return "\n".join(lines) + ("\n" if rng.random() < .8 else "")


_FITS = {}


def _fits(msg):
    """The lines that the repair of `msg` changes (found by asking the Python), so most cases reach an edit."""
    if msg not in _FITS:
        from decomprepair.compile_error_repairs import repair
        _FITS[msg] = [t for t in LINES if repair("s32 f(u8 *a, s32 b) {\n    s16 x;\n" + t + "\n}", 3, msg) is not None]
    return _FITS[msg]


def repair_args(rng):
    msg = rng.choice(MESSAGES)
    fits = _fits(msg)
    if fits and rng.random() < 0.8:
        body = [rng.choice(LINES) for _ in range(rng.randint(0, 2))]
        at = rng.randint(0, len(body))
        body.insert(at, rng.choice(fits))
        src = "\n".join(rng.sample(HEADS, rng.randint(0, 2)) + ["s32 f(u8 *a, s32 b) {", "    s16 x;"] + body + ["}"]) + "\n"
        line = src.split("\n").index(body[at]) + 1 if rng.random() < 0.85 else rng.choice([0, 1, 2])
    else:
        src = source(rng)
        n = src.count("\n") + 1
        line = rng.choice([0, 0] + [rng.randint(1, n + 1) for _ in range(6)])
    args = [src, line, msg]
    if rng.random() < 0.6:
        args.append(rng.choice([0, 0, 1, 2, 3]))
    return args


DIAG = [
    "func.c:{n}: error: invalid operands to binary +", "func.c:{n}: error: called object is not a function",
    "func.c:{n}: warning: assignment makes pointer from integer", "func.sn.i:{n}: error: wrong type argument to bit-complement",
    "cfe: Error: func.c, line {n}: Unacceptable operand of '+'.", "cfe: Error: func.c, line {n}: Unacceptable operand of == or !=.",
    "cfe: Error: func.c, line {n}: Bad operand type for += or -=.", "cfe: Error: func.c, line {n}: Cast a pointer into a non-integral type.",
    "cfe: Error: func.c, line {n}: Cast a non-integral type into a pointer.", "cfe: Error: func.c, line {n}: Dereferenced a non-pointer.",
    "cfe: Error: func.c, line {n}: The number of arguments doesn't agree.", "cfe: Error: func.c, line {n}: Unacceptable operand of a shift operator.",
    "cfe: Error: func.c, line {n}: Unacceptable operand of relational operator.", "cfe: Error: func.c, line {n}: Something unknown.",
    "cfe: Error: func.c, line {n}: Should only subscript an array with an integral expression.",
    "cfe: Error: func.c, line {n}: Non-function name referenced in function call.", "cfe: Error: func.c, line {n}: Unacceptable operand of an additive operator.",
    "  func.c:{n}: error: void value not ignored as it ought to be  ", "noise: nothing here", "func.c:{n}: error: too few arguments to function `f'",
]


def diag_args(rng):
    out = []
    for _ in range(rng.randint(0, 6)):
        out.append(rng.choice(DIAG).format(n=rng.choice([0, 1, 2, 3, 21, 69, 7])))
    return ["\n".join(out) + rng.choice(["", "\n"])]


def compact_args(rng):
    src = source(rng)
    if rng.random() < 0.6:
        src = src.replace("    x", "    \t x", 1).replace(";", "; /* c */  ", 1).replace("\n", "\n\n\n", 1)
    if rng.random() < 0.3:
        src += "   \n"
    return [src]


FUNCTIONS = {"compile_error_repairs.repair": repair_args, "compile_error_repairs.diagnostics": diag_args,
             "compile_error_repairs.compact": compact_args}
