"""Generators for byte_pointer_sum_int_first: `*(s32 *)(base + idx)` over a byte pointer, and `v = X + (P + I);`."""
from .wave3_m_common import func

DECLS = ["char *base;", "u8 *base;", "unsigned char *base;", "int *base;", "char **base;", "u8 base[16];", "extern char base[];", "s32 base[4];", "void *base;"]
INDEXES = ["idx", "i << 2", "idx * 4", "foo(i)", "i == 1 ? 4 : 8", "(i << 2)", "base", "i = 3", "i++", "*q", "i & 0xFF", "a + b", "-i"]
CASTS = ["(s32 *)", "(u16 *)", "(struct Foo *)", "(char*)", "(int)"]


def variants(rng):
    decl = rng.choice(DECLS)
    lines = [f"    {decl}", "    int idx, i, a, b;", "    int *q;", "    int v, temp_s5;"]
    uses = []
    for _ in range(rng.randint(1, 3)):
        form = rng.randrange(4)
        idx = rng.choice(INDEXES)
        if form == 0:
            uses.append(f"x = *{rng.choice(CASTS)}(base + {idx});")
        elif form == 1:
            uses.append(f"x = *{rng.choice(CASTS)} ( base + {idx} );")
        elif form == 2:
            uses.append(f"v = {rng.choice(['temp_s5', 'i << 2', '*q', 'a & 1'])} + (base + {idx});")
        else:
            uses.append(f"v = temp_s5 + (  base+({idx}) );")
    body = "\n".join(lines) + "\n    " + "\n    ".join(uses)
    if rng.random() < .1:
        body = body.replace("base", "q", 1)
    src = func(rng, body)
    if rng.random() < .15:
        src = decl.rstrip(";").join(["", ""]) + ";\n" + src if decl.startswith("extern") else src
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"byte_pointer_sum_int_first.variants": variants}
