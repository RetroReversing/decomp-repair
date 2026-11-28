"""Generators for asm_symbol_read_width (tests/module_diff.py): C table reads of a guessed width plus the target's loads."""
from .wave3_m_common import func

SYMS = ["D_80109688", "D_800C46FC", "TABLE", "D_800C0000"]
INTS = ["u16", "s32", "u8", "s8", "int", "unsigned short", "unsigned char", "s16", "u32", "f32", "short"]
LOADS = ["lb", "lbu", "lh", "lhu", "lw"]


def _src_read(rng, sym):
    t = rng.choice(INTS)
    k = rng.random()
    if k < .3:
        return f"*((({t}) *) ({sym} + i * 4))".replace("(({t})", f"(({t}") if False else f"*(({t} *) ({sym} + i * 4))"
    if k < .4:
        return f"__repair_inline(*(({t} *) ({sym} + o)))"
    if k < .5:
        return f"idh(*(({t} *) ({sym} + o)))"
    if k < .62:
        off = rng.choice(["0x210A", "0x10", "8", "12", "0x210A", "0x10"] + ["08"] * (rng.random() < .03))
        o = rng.choice(["M2C_UNK", "f32", "float", "s16", "u8", "s8", t])
        form = rng.choice(["*({o} *)((s8 *)&{sym} + {off} + o)", "*({o} *)(((s8 *)&{sym} + {off}))", "*(({o} *)((char *)&{sym} + {off}))"])
        return form.format(o=o, sym=sym, off=off)
    if k < .75:
        wrap = rng.choice(["*(s32 *)(({i} * 0x10) + {sym} + k)", "*((s32 *)((s8 *){sym} + ({i} * 2)))", "*(M2C_UNK *)({sym} + {i})", "*(u32 *)(g(1) + {sym})", "*(int *)(*(s32 *)({sym} + 4) + 2)",
                          "*(s32 *)(M2C_FIELD({sym}, 4) + o)", "*(s32 *)(*(u8 *)(x + 1) + {sym}"])
        return wrap.format(i=rng.choice(["i", "(j)"]), sym=sym)
    if k < .87:
        return rng.choice(["*(s32 *)(({i}) + {sym})", "*(u16 *)({sym} + ({i}))", "*(M2C_UNK8 *)({i} + {sym})", "*(u16 *)({i} + {sym} + 1)", "*(s32 *)({sym} + {i} - 1)"]).format(i=rng.choice(["id * 2", "g[1]", "(i)", "n"]), sym=sym)
    if k < .97:
        return rng.choice(["*(({i}) + {sym})", "*(({i} * 2) + {sym})", "*({sym} + {i})", "*(x + {sym} + y)", "*((u8 *)({i} + {sym}))", "*(p + i)", "*(({i}) + p)"]).format(i=rng.choice(["id", "(id) * 2", "i + 1"]), sym=sym)
    return "(int) 0.0002f"


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 2))
    decls = ""
    for s in syms:
        r = rng.random()
        if r < .7:
            decls += f"extern {rng.choice(['char', 'u8', 's8', 'u8'])} {s}[];\n"
        elif r < .8:
            decls += f"extern u8 {s};\n"
    helpers = rng.choice(["", "static s32 idh(s32 x) { return x; }\n", "inline static u8 __repair_inline(u8 v) { return v; }\n", "static inline int idh(int x) { return x; }\nstatic int __repair_inline(int y) { return y; }\n"])
    body = ""
    if rng.random() < .4:
        body += f"    char *p;\n    p = {rng.choice(syms)};\n" if rng.random() < .8 else "    u8 *p;\n    p = TABLE;\n    p = q;\n"
    for _ in range(rng.randint(1, 5)):
        r = _src_read(rng, rng.choice(syms))
        body += rng.choice([f"    x = {r};", f"    if ({r} & 4) {{ y = 1; }}", f"    return {r};", f"    y = (u16) {r} + 1;", f"    z = ({rng.choice(['s16', 'u8', 'f32'])}) {r};"]) + "\n"
    asm = ""
    for _ in range(rng.randint(0, 6)):
        s = rng.choice(syms)
        op = rng.choice(LOADS)
        k = rng.random()
        if k < .3:
            asm += f"/* 1 */ {op} $a1, %lo({s})($a1)\n"
        elif k < .4:
            off = rng.choice(["0x210A", "0x10", "8", "12", "0x210A", "0x10"] + ["08"] * (rng.random() < .03))
            asm += f"{op} $v0, %lo({s}+{off})($v0)\n"
        elif k < .75:
            r1, r2 = rng.choice(["$v0", "$v1", "$a0"]), rng.choice(["$v0", "$v1", "$a1"])
            asm += f"lui {r1}, %hi({s})\naddiu {r1}, {r1}, %lo({s})\n" + rng.choice(["", "/* c */\n", "sll $t0, $a0, 2\n", f"lw {r1}, 0($sp)\n", f"move {r1}, $zero\n"])
            asm += f"addu {r2}, {r1}, $a0\n" if rng.random() < .8 else f"addu {r2}, $a0, {r1}\n"
            asm += f"{op} $v0, 0({r2})\n" if rng.random() < .8 else f"{op} {r2}, 0({r2})\n"
        else:
            asm += rng.choice(["nop\n", "jr $ra\n", f"sw $v0, %lo({s})($a0)\n", f"{op} $t0, 4($sp)\n", "addiu $sp, $sp, -8\n", "bne $v0, $zero, 1f\n"])
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [decls + helpers + func(rng, body), name, asm]


FUNCTIONS = {"asm_symbol_read_width.variants": variants}
