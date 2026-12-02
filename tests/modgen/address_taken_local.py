"""Generators for address_taken_local: the module's own blitter shape with varied locals, spoilers and noise."""
from . import common


def variants(rng):
    locs = rng.sample(["dsdx", "dtdy", "texw", "rows", "step", "k"], rng.randint(2, 4))
    decls = "".join(f"    {rng.choice(['s32', 'u32', 'int', 'f32'])} {n};\n" for n in locs)
    if rng.random() < .2:
        decls += "    u8 *pixels;\n"
    if rng.random() < .15:
        decls += f"    s32 {locs[0]}2 = 3;\n"
    stmts = ""
    for n in locs:
        stmts += f"    {n} = img->{rng.choice(['w', 'h'])} + {rng.randint(0, 9)};\n"
        if rng.random() < .15:
            stmts += f"    {n} = 0;\n"
        if rng.random() < .1:
            stmts += f"    {n} += 1;\n"
        if rng.random() < .1:
            stmts += f"    use(&{n});\n"
        if rng.random() < .1:
            stmts += f"    {n}++;\n"
    reads = "".join(f"            GFX({rng.choice(locs)}, {rng.choice(locs)});\n" for _ in range(rng.randint(0, 4)))
    text = (f"s32 blit(Img *img, s32 x0)\n{{\n{decls}\n{stmts}    setup(0);\n    switch (img->fmt) {{\n    case 16:\n"
            f"        while (x0 > 0) {{\n{reads}            x0 -= 8;\n        }}\n        break;\n    case 32:\n"
            f"        while (x0 > 0) {{\n{reads}            x0 -= 4;\n        }}\n        break;\n    }}\n    return {locs[0]};\n}}\n")
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["blit"] * 15 + ["gone"])]


FUNCTIONS = {"address_taken_local.variants": variants}
