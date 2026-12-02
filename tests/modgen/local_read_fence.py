"""Generators for local_read_fence: a display-list builder with pointer locals read once, plus spoilers."""
from . import common


def variants(rng):
    ptrs = rng.sample(["data", "tex", "pal", "buf"], rng.randint(1, 3))
    decls = "".join(f"    {rng.choice(['u8 *', 'void *', 'u32 *'])}{p};\n" for p in ptrs)
    decls += "    s32 off;\n    s32 scale;\n"
    if rng.random() < .1:
        decls += f"    u8 *{ptrs[0]}2 = 0;\n"
    body = ""
    for p in ptrs:
        body += f"    {p} = img->{rng.choice(['data', 'pal'])};\n"
    body += "    off = 0;\n    while (img->h > 0) {\n"
    for p in ptrs:
        for _ in range(rng.choice([0, 1, 1, 1, 2])):
            body += "        " + rng.choice([
                f"GFX(0xFD100000, (u32)({p} + off));", f"GFX(0xF2, {p});", f"use(&{p});", f"{p}++;",
                f"{p} += 4;", f"if ({p}) g(off);", f"g(({p}));", f"__fence_{p} = 0;"]) + "\n"
    body += "        off += img->w;\n        img->h -= 1;\n    }\n"
    text = f"s32 build(Img *img, s32 x)\n{{\n{decls}\n{body}    return off;\n}}\n"
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["build"] * 15 + ["gone"])]


FUNCTIONS = {"local_read_fence.variants": variants}
