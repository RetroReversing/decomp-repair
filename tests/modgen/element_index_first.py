"""Generators for element_index_first (tests/module_diff.py): global arrays of integers indexed in a function."""
from . import common

TYPES = ["s32", "u32", "int", "unsigned int", "unsigned  int", "s16", "u16", "short", "unsigned short", "s8", "u8", "char", "unsigned char",
         "float", "signed char", "long"]
INDEX = ["i", "0", "i + 1", "j * 2", "a[i]", "i++", "f(i)", "k - 1", "(i)", "i, j", "i = 2", "3", "x ? 1 : 2", "i & 3", "i][0"]


def source(rng):
    arrays = rng.sample(["tab", "D_80001000", "names", "buf"], rng.randint(1, 3))
    header = []
    for a in arrays:
        pre = rng.choice(["extern ", "static ", ""])
        header.append(f"{pre}{rng.choice(TYPES[:12] * 3 + TYPES)} {a}[{rng.choice(['', '10', '0x20'])}];")
    if rng.random() < .1:
        header.append(f"extern s32 {arrays[0]}[4];")
    out = header + ["", "void f(int i, int j) {"]
    if rng.random() < .3:
        out.append(f"    s32 {rng.choice(arrays)};")
    for _ in range(rng.randint(1, 5)):
        a = rng.choice(arrays)
        idx = rng.choice(INDEX[:6] * 3 + INDEX)
        r = rng.random()
        if r < .5:
            out.append(f"    {a}[{idx}] = {a}[{rng.choice(INDEX[:4])}] + 1;")
        elif r < .7:
            out.append(f"    x = &{a}[{idx}];")
        elif r < .85:
            out.append(f"    x = {a}[0][{idx}];")
        else:
            out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    src = source(rng)
    # the header argument holds some of the declarations half of the time
    lines = src.split("\n")
    if rng.random() < .5:
        cut = src.index("\nvoid f")
        return [src[cut + 1:], "f", src[:cut]]
    return [src, rng.choice(["f"] * 19 + ["g"]), ""]


FUNCTIONS = {"element_index_first.variants": variants}
