"""Generators for narrow_sum_unsigned_constant (tests/module_diff.py): halfword stores of sums with 16-bit constants."""
from . import common

LEFT = ["*(u16 *)(arg0 + 4)", "*(s16 *) arg0", "*((u16 *) (D_80001000 + x))", "(*(unsigned short *)p)", "*(short*)q", "D_80002000", "D_80002010[x]",
        "D_80002020[1][2]", "temp = x", "*(u32 *)p", "*((s16 *)arg0 + 2)", "D_80003000", "*(u16*)x == 1"]
RIGHT = ["D + (x + 0xFFC7)", "x + 0x8000", "x + 0x7FFF", "(y << 2) + 0xFFFF + 0x9000", "x + 0xFFC7U", "x + 0xffc7", "0x8001", "x + 0x10000", "x + 0xFFC7L",
         "f(0xABCD)", "a.0xFFFF", "x + 0xFFFFFF", "x + 0X9abc", "arg0 + 0xFFC7 /* 0xFFFF */", "x + 0xFFF"]
DECLS = ["extern u16 D_80002000;", "extern s16 D_80002010[4];", "extern short D_80002020[2][3];", "extern unsigned short D_80003000;", "extern u32 D_80004000;",
         "extern s16 D_80002000 ;", "  extern u16 D_80003000[];"]


def stmt(rng):
    t = rng.choice(["{l} = {r};", "{l} = {r};", "    {l} = {r};", "do {{ {l} = {r}; }} while (0);", "if (c) {l} = {r};", "{{ {l} = {r}; }}", "x = {r};", "({l}) = {r};"])
    return t.format(l=rng.choice(LEFT), r=rng.choice(RIGHT))


def source(rng):
    out = [rng.choice(DECLS) for _ in range(rng.randint(0, 3))]
    body = "\n    ".join(stmt(rng) if rng.random() < .8 else common.c_text(rng, 4) for _ in range(rng.randint(0, 4)))
    out.append("void func_80001000(s32 arg0) {\n    " + body + "\n}")
    if rng.random() < .2:
        out.append("void func_80002000(void) {\n    " + stmt(rng) + "\n}")
    if rng.random() < .1:
        out[-1] += "\n" + rng.choice(DECLS)
    return "\n".join(out) + rng.choice(["\n", ""])


def variants(rng):
    return [source(rng), rng.choice(["func_80001000"] * 6 + ["func_80002000", "missing"])]


FUNCTIONS = {"narrow_sum_unsigned_constant.variants": variants}
