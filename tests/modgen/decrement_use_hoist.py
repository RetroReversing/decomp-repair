"""Generators for decrement_use_hoist: the module's strip-loop shape with varied decrements, updates and spoilers."""
from . import common


def variants(rng):
    n = rng.choice(["n", "k"])
    dec = rng.choice([f"{n}--;", f"--{n};", f"{n} -= 1;", f"{n} -= 2;", f"{n}++;"])
    between = rng.choice([
        "GFX(0xF2000000, (n << 2) & 0xFFF);", "GFX(1, 2);", "GFX(3, 4);", "D_80107890 += strip;", "texw = 3;", "strip = 4;", "strip = 2;",
        f"if (rows) {{ offset += {n}; }}"]).replace("n", n) 
    upd = rng.choice([
        "offset += texw * (n << 2);", "offset += texw * (n << 2);", "offset = n + texw;", "offset += texw * n;", "strip = n << 1;", "strip -= n;", "offset += f(n);", "offset += texw;",
        "n = n + 1;", "D_1 += n;", "offset += n++;", "offset |= texw * n;"]).replace("n", n, 1) if rng.random() < .95 else "offset += n;"
    upd = upd.replace("fu" + n + "c", "func")
    inner = "    {\n" if rng.random() < .12 else ""
    close = "    }\n" if inner else ""
    text = (f"s32 strips(Img *img, s32 rows, s32 texw)\n{{\n    s32 {n};\n    s32 offset;\n    s32 strip;\n\n    offset = 0;\n    strip = 1;\n"
            f"    while (rows >= 2) {{\n        {n} = rows;\n        rows -= {n} - 1;\n        {dec}\n"
            f"        {between}\n{inner}        {upd}\n{close}    }}\n    return offset;\n}}\n")
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["strips"] * 15 + ["gone"])]


FUNCTIONS = {"decrement_use_hoist.variants": variants}
