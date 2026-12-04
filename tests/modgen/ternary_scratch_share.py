"""Generators for ternary_scratch_share (tests/module_diff.py): the blitter's `h = y1 - y0; texh = h + 1;` pairs and `(c ? a : b)` operands."""
import random

DECLS = ["h", "texh", "top", "n", "w", "x"]
TYPES = ["s32", "int", "u8", "unsigned short", "s16"]


def cond(rng):
    c = rng.choice(["texw * n - 1", "n", "a", "(a + b)"])
    a = rng.choice([f"({c})", c])
    return rng.choice([f"(({c}) < 0x800 ? ({c}) : 0x7FF)", f"({c} ? {a} : 3)", f"(n ? (m ? 1 : 2) : 3)", f"(h = n ? 1 : 2)", f"(foo(a ? 1 : 2))"])


def statement(rng):
    lead = rng.choice(["    ", "\t", ""])
    k = rng.random()
    v = rng.choice(DECLS)
    u = rng.choice(DECLS)
    if k < .3:
        return f"{lead}{v} = {rng.choice(['y1 - y0', 'a + b', u + ' + 1', v + ' + 1'])};\n{lead}{u} = {rng.choice([v + ' + 1', 'x - ' + v, v + ' * ' + v, '3', v])};\n"
    if k < .6:
        return f"{lead}*cursor++ = 0x07000000 | (({cond(rng)} & 0xFFF) << 12);\n"
    if k < .7:
        return f"{lead}{v} = {cond(rng)};\n"
    if k < .8:
        return f"{lead}return {cond(rng)};\n"
    if k < .85:
        return f"{lead}g(&{v});\n"
    return f"{lead}{v} = {rng.choice(['n', 'rows', '0'])};\n"


def args(rng):
    name = rng.choice(["blit"] * 9 + ["Foo::bar"])
    decls = "".join(f"    {rng.choice(TYPES[:2] if rng.random() < .85 else TYPES)} {d};\n" for d in rng.sample(DECLS, rng.randint(2, 6)))
    body = "".join(statement(rng) for _ in range(rng.randint(2, 8)))
    if rng.random() < .05:
        body += "    __asm__(\"nop\");\n"
    src = f"extern u32 *cursor;\ns32 {name}(s32 a, s32 b, s32 texw, s32 rows)\n{{\n{decls}\n{body}}}\n"
    return [src, name if rng.random() < .95 else "other", rng.choice(["", "extern int x;"])]


FUNCTIONS = {"ternary_scratch_share.variants": args}
