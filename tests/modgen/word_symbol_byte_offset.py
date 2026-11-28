"""Generators for word_symbol_byte_offset (tests/module_diff.py): `extern s32 X;` words used as `&X` in sums, inside
casts, parentheses and dereferences, with the ordinary (indexed, member) uses as spoilers."""
from . import common

SYMS = ["D_80100000", "sTable", "D_80100010", "gWords"]


def use(rng, sym):
    off = rng.choice(["off", "(i * 0x10)", "idx", "0x20", "(a + b) * 4"])
    return rng.choice([
        f"x = *((&{sym}) + {off});", f"x = *({off} + (&{sym}));", f"x = *(&{sym} + {off});", f"*((&{sym}) + {off}) = 3;",
        f"p = (&{sym}) + {off};", f"p = &{sym} + {off};", f"p = {off} + &{sym};", f"y = f(&{sym}, {off});",
        f"p = (u8 *)&{sym} + {off};", f"p = (u8 *)(&{sym}) + {off};", f"x = {sym};", f"p = &{sym};", f"p = &{sym}[2];",
        f"x = *(s32 *)((u8 *)&{sym} + {off});", f"return *(&{sym} + {off});", f"x = a + *(({off}) + (&{sym}));",
        f"p = &{sym}++ + 1;", f"if (a && &{sym} + 1) x = 1;", f"x = (1 + (&{sym}));", f"x = &{sym}.f + 1;", f"x = *(a ? (&{sym} + {off}) : 0);",
        f"x = a - *(&{sym} + {off});", f"x = (&{sym}) + {off} + 1;", f"x = *((&{sym}) + ({off}));", f"x = *(((&{sym}) + {off}));",
    ])


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    decls = []
    for s in syms:
        decls.append(f"extern {rng.choice(['s32', 's32', 'u32', 'int', 'M2C_UNK', 'u8', 's16'])} {s};")
    body = [("    " + use(rng, rng.choice(syms))) for _ in range(rng.randint(1, 5))]
    if rng.random() < .1:
        body.insert(0, "    // &" + syms[0] + " + 1")
    src = "\n".join(decls) + "\nvoid func_80001000(int a, int b) {\n    int i;\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"]), ""]


FUNCTIONS = {"word_symbol_byte_offset.variants": variants}
