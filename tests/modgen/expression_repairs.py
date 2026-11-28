"""Generators for expression_repairs (tests/module_diff.py): bodies with each of the shapes the repairs look for."""
from . import common


def cases(rng):
    pieces = []
    if rng.random() < .6:
        pieces.append(rng.choice(["x = (a + b) & 0xFFFF;", "y = (s->p - 4) & 0xFF;", "z = (o.q + 0x10) & 0xff;", "w = (a - n) & 0xFFFFF;", "v = (a.b->c + 1) & 0xFF;"]))
    if rng.random() < .5:
        w, n = rng.choice(["w", "wide"]), rng.choice(["n", "small"])
        t = rng.choice(["u16", "u8"])
        pieces.insert(0, f"s32 {w}; {t} {n};") if rng.random() < .8 else None
        pieces.append(f"{n} = {w};")
        if rng.random() < .3:
            pieces.append(f"{n} = {w};")
        pieces.append(rng.choice([f"x = ({n} - 3) & 0xFFFF;", f"x = ({w} - {n}) & 0xFFFF;", f"foo({n});"]))
    if rng.random() < .5:
        pieces.append(rng.choice(["p = (u16 *)base + idx;", "q = (s32 *) base + idx;", "r = ((u8 *)buf + k);", "foo((s8 *)base + idx, 1);", "x[(u32 *)b + i] = 1;", "(s16 *)b + i++;", "m = (u16 *)f + g(1);"]))
    if rng.random() < .5:
        pieces.append(rng.choice(["a = (u32)&D_80001000;", "a = (s32)(&D_80001000);", "a = (int)D_80002000;", "a = (unsigned int)(D_80002000);", "a = (u32)D_80003000;", "a = (u32) ( & D_8000100 );", "a = (u32)(D_80001000;"]))
    if rng.random() < .5:
        pieces.append(rng.choice(["{ t = 1; helper(g_ptr, 3); }", "if (c) { h(g_ptr, 1); }", "{ u = 2;\n  call(g_ptr, v);\n}", "helper(g_ptr, 2);"]))
    if rng.random() < .5:
        pieces.append(rng.choice(["s32 aa; s32 bb; s32 cc;", "int aa;\n    int bb;\n    int cc;"]))
        pieces.append(rng.choice(["aa = bb + cc;", "cc = aa + bb;", "aa = bb + dd;"]))
    if rng.random() < .05:
        pieces.append("#if 0")
    rng.shuffle(pieces)
    externs = ["extern void *g_ptr;", "extern char *h_ptr;", "extern u8 D_80002000[];", "extern const unsigned s32 D_80003000 [ ] ;", "extern s32 D_80001000;", "extern volatile int *o_ptr;"]
    head = "\n".join(rng.sample(externs, rng.randint(0, 4)))
    body = "\n    ".join(pieces)
    src = f"{head}\nvoid f(s32 a, s32 b)\n{{\n    {body}\n}}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 19 + ["zz"]), rng.choice(["mips"] * 6 + ["ppc", "x86", "arm", "thumb", "sh", ""])]


FUNCTIONS = {"expression_repairs.variants": cases}
