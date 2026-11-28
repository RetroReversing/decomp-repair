"""Generators for opaque_symbol_base (tests/module_diff.py): byte-store runs around one symbol, in both spellings, with asm evidence."""
from . import common

BYTES = ["u8", "s8", "char", "unsigned char", "signed char", "u16", "s32"]


def store(rng, sym, k):
    kind = rng.choice(BYTES[:5] * 12 + BYTES[5:])
    value = rng.choice(["0", "1", "v1", "arg0 & 0xFF", "f(a)", "x++", "(u8)a", "temp_v0 + 3", "-1"])
    ks = rng.choice([str(k), f"0x{k:x}", f"({k})", f"-{k}", f"- {k}", f"0{k}" if rng.random() < .02 else str(k)])
    if rng.random() < .5:
        return f"    M2C_FIELD(&{sym}, {kind} *, {ks}) = {value};"
    return f"    (*({kind} *)(({kind} *)&{sym} + {ks})) = {value};"


def cases(rng):
    syms = ["D_80001000", "sym", "base", "D_80002000"]
    sym = rng.choice(syms)
    externs = [f"extern {rng.choice(BYTES[:5])} {n};" for n in rng.sample(["g_a", "g_b", "g_c", "g_d", "D_80003000", sym], rng.randint(1, 5))]
    body = []
    for _ in range(rng.randint(4, 10)):
        s = sym if rng.random() < .93 else rng.choice(syms)
        body.append(store(rng, s, rng.randint(0, 6)))
        if rng.random() < .15:
            body.append(common.c_text(rng, 3))
        if rng.random() < .1:
            body.append(rng.choice(["    volatile int q;", "    asm(\"nop\");", "    // note", "    /* { */"]))
    src = "\n".join(externs) + "\nvoid f(void) {\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        src = "void g(void) {}\n" + src
    reg = rng.choice(["$v0", "$v1", "$a0"])
    stores = "\n".join(f"sb $zero, {rng.randint(-4, 8)}({reg})" for _ in range(rng.choice([2, 3, 3, 4, 5])))
    asm = rng.choice([f"lui {reg}, %hi({sym})\naddiu {reg}, {reg}, %lo({sym})\n{stores}"] * 4 + [f"lui {reg}, %hi({sym})\naddiu {reg}, {reg}, %lo({sym})\n{stores}", f"addiu $v0, $v0, %lo(other)\n{stores}", "", stores])
    return [src, rng.choice(["f"] * 19 + ["g", "zz"]), asm]


FUNCTIONS = {"opaque_symbol_base.variants": cases}
