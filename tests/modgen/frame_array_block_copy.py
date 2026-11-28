"""Generators for frame_array_block_copy (tests/module_diff.py): m2c's one-float-per-element stores of consecutive frame array elements."""
from . import common


def store(ptr, off, x, style, kind):
    if style == 0:
        return f"    ((Field_{kind} *) (((char *) {ptr}) + {off}))->v = {x};\n"
    return f"    M2C_FIELD({ptr}, {kind} *, {off}) = {x};\n"


def variants(rng):
    out = []
    if rng.random() < .6:
        out.append(f"#define spFC stack_spF8[1]\n#define spF8 stack_spF8[0]\n#define sp100 {rng.choice(['stack_spF8[2]', 'other[2]', 'plain'])}\n")
    body = ""
    for _ in range(rng.randint(1, 3)):
        kind = rng.choice(["f32", "f32", "f32", "s32", "u16", "float"])
        ptr = rng.choice(["arg7", "out", "arg7"])
        n = rng.randint(1, 5)
        style = rng.randint(0, 1)
        base = rng.choice([0, 0, 4, 8, 0x10, 0x1F, 0x10])
        arr = rng.choice(["a", "stack_spF8", "a"])
        idx0 = rng.choice([0, 1, 3])
        for i in range(n):
            x = rng.choice([f"{arr}[{idx0 + i}]", f"{arr}[{idx0 + i}]", f"{arr}[ {idx0 + i} ]", "spF8", "spFC", "sp100", "(f32) x", f"({kind}) {arr}[{idx0 + i}]", f"{arr}[{idx0 + i + rng.choice([0, 0, 0, 1])}]", "q"])
            off = base + 4 * i + (rng.choice([0, 0, 0, 4]) if rng.random() < .1 else 0)
            offs = hex(off) if rng.random() < .3 else str(off)
            if rng.random() < .03:
                offs = "010"
            if rng.random() < .1 and style == 0:
                body += store(ptr if rng.random() < .9 else "other", offs, x, style, kind)
            else:
                body += store(ptr, offs, x, style, kind)
        if rng.random() < .3:
            body += "    other = 1;\n"
    if rng.random() < .15:
        out.append("typedef struct { f32 v[2]; } Block2_f32;\n")
    src = "".join(out) + "void func_80001000(void) {\n" + body + "}\n"
    if rng.random() < .15:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"frame_array_block_copy.variants": variants}
