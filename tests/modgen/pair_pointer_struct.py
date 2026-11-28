"""Generators for pair_pointer_struct: `pa = &G; pb = pa + 1;` with `*pa` uses, product/cast/move variations, headers with externs."""

PY = "/Users/alasdairmorrison/RR/decompdecomp-source/.venv/bin/python"


def args(rng):
    kind = rng.choice(["s32"] * 6 + ["int", "u16", "unsigned  int", "float"])
    ptr_kind = kind if rng.random() < .93 else rng.choice(["s32", "u8"])
    ptr2_kind = ptr_kind if rng.random() < .9 else "s16"
    g = rng.choice(["gSum", "gSum", "G", "D_80001000"])
    x, y = rng.choice([("pa", "pb")] * 8 + [("pa", "pa"), ("p", "q")])
    uses = ["    *{x} = buf[y];", "    *{x} += buf[gIndex + y];", "    r = (s32) ((f32) *{x} * 0.5f);", "    r = y * *{x};",
            "    r = r * y * *{x};", "    r = (u8) *{x};", "    r = a[*{x}];", "    r = (T *) *{x};", "    {x}++;", "    r = {x}[1];",
            "    r = (f32) (s32) *{x};", "    r = f(y) * *{x};", "    *{y} = r;", "    r = (*{x});"]
    good = uses[:3] + uses[5:6] + uses[10:11] + uses[12:13]
    body = [rng.choice(good if rng.random() < .85 else uses) for _ in range(rng.randint(1, 5))]
    ext = f"extern {kind} {g};\n" if rng.random() < .8 else ""
    head = f"extern {kind} {g};" if rng.random() < .3 else ""
    gap = rng.choice(["", "", "    r = 1;\n"])
    src = (ext + "extern s32 gIndex;\n\nvoid f(unsigned char *buf, s32 y)\n{\n"
           f"    {ptr_kind} *{x};\n    {ptr2_kind} *{y};\n    s32 r;\n    {x} = &{g};\n{gap}    {y} = {x} + 1;\n" if rng.random() < .1 else
           ext + "extern s32 gIndex;\n\nvoid f(unsigned char *buf, s32 y)\n{\n"
           f"    {ptr_kind} *{x};\n    {ptr2_kind} *{y};\n    s32 r;\n    {x} = &{g};\n    {y} = {x} + 1;\n")
    src += "\n".join(body).format(x=x, y=y) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("Pair_", "Pair_") + f"typedef int Pair_{g};\n"
    return [src, "f" if rng.random() < .95 else "g", head]


FUNCTIONS = {"pair_pointer_struct.variants": args}
