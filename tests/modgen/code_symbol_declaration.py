"""Generators for code_symbol_declaration (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

NAMES = ["func_800393F4", "func_80039F4C", "func_8003A1", "callback", "table", "func_12345", "handler"]


def use(rng, n, array):
    return rng.choice([
        f"p->cb = &{n};", f"x = (s8 *)&{n} + 4;", f"x = &{n} + 0x10;", f"x = &{n} + (a + 1);", f"x = &{n} + 2 * y;", f"x = &{n} + y[1];",
        f"foo(&{n});", f"foo({n});", f"{n}();", f"y = *&{n};", f"y = {n}[1];", f"z = (char *) &{n} + 8;", f"q = &{n} + k;",
        f"w = a && &{n};", f"w = a & {n};", f"v = s->{n};", f"v = (u8 *)&{n} + 3U;", f"r = & {n};", f"t = {n};"] + ([f"u = {n};", f"u = {n} + 4;"] if array else []))


def variants(rng):
    names = rng.sample(NAMES, rng.randint(1, 3))
    header, uses = [], []
    for n in names:
        arr = rng.random() < .25
        t = rng.choice(["M2C_UNK", "M2C_UNK8", "s32", "u8", "f32", "unsigned int", "signed char", "void", "struct Foo", "long", "const u8"])
        pre = "extern const " if rng.random() < .1 else "extern "
        header.append(f"{rng.choice(['', ' '])}{pre}{t} {n}{'[]' if arr else ''};")
        for _ in range(rng.randint(1, 3)):
            uses.append("    " + use(rng, n, arr))
    callees = ""
    if rng.random() < .3:
        callees = f"void {rng.choice(names)}(void) {{}}\n"
    if rng.random() < .2:
        header.append(f"extern void {rng.choice(names)}(void);")
    if rng.random() < .1:
        uses.append(common.c_text(rng, 2))
    src = func(rng, "\n".join(uses))
    where = rng.random()
    if where < .6:
        src = "\n".join(header) + "\n" + src
        hdr = ""
    else:
        hdr = "\n".join(header)
    return [src, "func_80001234" if rng.random() < .96 else "x", hdr, callees]


FUNCTIONS = {"code_symbol_declaration.variants": variants}
