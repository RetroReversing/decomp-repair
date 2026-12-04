"""Generators for byte_mask_halfword_local (tests/module_diff.py): byte locals set as `(E & M) & 0xFF`, `(u8) (E & M)` or through a temp."""
from . import common

TYPES = ["u8", "u8", "unsigned char", "u32", "s32", "int", "unsigned", "unsigned int", "s16", "float"]


def rhs(rng, e, m):
    k = rng.randint(0, 5)
    if k == 0:
        return f"({e} & {m}) & 0xFF"
    if k == 1:
        return f"(u8) ({e} & {m})"
    if k == 2:
        return f"(unsigned char) ({e} & {m})"
    if k == 3:
        return f"({e} & {m}) & 255"
    if k == 4:
        return f"(u8) ({e} & {m}) "
    return f"({e}) & 0xFF"


def source(rng, name):
    ts = [rng.choice(TYPES) for _ in range(3)]
    decls = [f"    {ts[0]} b;", f"    {ts[1]} lo;", f"    {ts[2]} v;", "    s32 t;"]
    if rng.random() < .15:
        decls.append("    s32 n;")
    m = rng.choice(["0x3F", "0x3f", "63", "0x1F", "0x100", "0", "010", "0x3Fu"])
    lines = []
    if rng.random() < .3:
        lines += [f"t = x & {m};", "b = t & 0xFF;"]
    else:
        lines.append(f"b = {rhs(rng, rng.choice(['x', 'x + 1', 'f(x)']), m)};")
    if rng.random() < .7:
        lines.append(rng.choice(["lo = (u8) (b & 0x1F);", "lo = (u8)(b & 0x1F);", "lo = b & 0x1F;", "lo = (u8) (b & K);"]))
    lines.append(rng.choice(["v = b + n;", "v = lo + 1;"]))
    lines.append(rng.choice(["*((s16 *) p) = v;", "*((u16 *) p) = v;", "g(v);"]))
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), rng.choice(["b++;", "b += 2;", "q = &b;", "if (n) {"]))
    if rng.random() < .15:
        lines.append(f"lo = {rhs(rng, 'y', m)};")
    return f"void {name}(s32 x, s32 n, void *p) {{\n" + "\n".join(decls) + "\n" + "\n".join("    " + l for l in lines) + "\n}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name if rng.random() < .96 else "other"), name]


FUNCTIONS = {"byte_mask_halfword_local.variants": args}
