"""Generators for frame_view_locals (tests/module_diff.py): the shape of tests/test_frame_view_locals.py, an m2c frame union
with views of several sizes, accessed directly, by address and by indexed byte offsets."""
import random


def args(rng):
    views = []
    off = 0x28
    pad_base = off
    kinds = ["f32", "s32", "u32", "u8", "s16", "f64", "s32 *", "weird", "int", "unsigned int"]
    sizes = {"f32": 4, "s32": 4, "u32": 4, "u8": 1, "s16": 2, "f64": 8, "s32 *": 4, "weird": 4, "int": 4, "unsigned int": 4}
    offsets = []
    for _ in range(rng.randint(1, 6)):
        k = rng.choice(kinds[:7] if rng.random() < .93 else kinds)
        if rng.random() < .15:
            off += rng.choice([0, 1, 4, 8])
        offsets.append((off, k))
        off += sizes[k] if rng.random() < .9 else 2
    decl = []
    for i, (o, k) in enumerate(offsets):
        flat = rng.random() < .2
        pad = o - pad_base
        if flat and pad == 0:
            decl.append(f"    {k} view_sp{o:X}_value;")
        else:
            padl = f"      unsigned char pad[{pad}];\n" if pad else ""
            if rng.random() < .03:
                padl = f"      unsigned char pad[{pad + 1}];\n"
            decl.append(f"    struct\n    {{\n{padl}      {k} value;\n    }} view_sp{o:X};")
    byt = f"    unsigned char bytes[{off - pad_base + rng.choice([0, 0, 4, 12])}];\n" if rng.random() < .8 else ""
    union = "  union\n  {\n" + byt + "\n".join(decl) + "\n  } m2c_initial_frame;\n"
    stmts = []
    for o, k in offsets:
        form = rng.choice(["v", "v", "set", "addr", "idx", "bin"])
        v = f"m2c_initial_frame.view_sp{o:X}.value"
        if form == "v":
            stmts.append(f"  t = {v} * 2;")
        elif form == "set":
            stmts.append(f"  {v} = get({rng.randint(0, 3)});")
        elif form == "addr":
            stmts.append(rng.choice([f"  load(&{v});", f"  load(& {v});", f"  t = a & {v};", f"  t = a && &{v};", f"  t = (s32 *) &{v};", f"  t = *&{v};", f"  {v} += 1;"]))
        elif form == "idx" and len(offsets) > 1:
            o2 = rng.choice(offsets)[0]
            x = o
            stmts.append(f"  t = *((s32 **) (((char *) (&(&m2c_initial_frame.view_sp{x:X}.value)[*idx])) + {rng.choice([hex(o2 - x), str(o2 - x), '0x10'] + (['010'] if rng.random() < .05 else []))}));")
        else:
            stmts.append(f"  t = {v} + 1;")
    if rng.random() < .05:
        stmts.append("  t = m2c_initial_frame.bytes[0];")
    if rng.random() < .04:
        stmts.append("  t = m2c_initial_frame;")
    if rng.random() < .04:
        stmts.append("  t = m2c_initial_frame.view_sp999.value;")
    src = "s32 load(f32 *);\ns32 *get(s32);\nvoid draw(s32 *idx) {\n" + union + "  s32 *t;\n" + "\n".join(stmts) + "\n}\n"
    return [src, rng.choice(["draw"] * 25 + ["missing"])]


FUNCTIONS = {"frame_view_locals.variants": args}
