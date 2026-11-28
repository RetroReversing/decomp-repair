"""Generators for loop_params_entry_copy: parameters read by loops, narrow ones, taken addresses, stack parameters assigned."""
import random


def src(rng):
    n = rng.randint(3, 8)
    kinds = [rng.choice(["s32", "s32", "u8", "s16", "f32", "unsigned char", "u16", "char *", "Ball *", "const s32 *", "short"]) for _ in range(n)]
    names = [f"p{i}" for i in range(n)]
    sig = ", ".join((f"{k}{p}" if k.endswith("*") else f"{k} {p}") for k, p in zip(kinds, names))
    if rng.random() < .05:
        sig = rng.choice(["", "void", "s32 a, ...", "s32", "(s32 a)"])
    decls = rng.choice(["    s32 cur;\n    s32 i;\n", "    u8 flags = 0;\n    u8 count = 0;\n    f32 px, *py;\n", "    s32 n;\n    n = 0;\n", "", "    s32 i = 0, j = 2;\n    f32 z[4];\n    cur = 0;\n"])
    inits = rng.choice(["", "    i = 0;\n", f"    cur = {rng.choice(names)};\n", "    n = 0;\n"])
    read = lambda: rng.choice(names)
    loops = [
        f"    for (i = 0; i < {read()}; i++) {{\n        plot({read()}, {read()});\n        {read()} = {read()} + 1;\n    }}\n",
        f"    while (step({read()}, {read()})) {{\n        {read()} -= 2;\n        {read()}++;\n    }}\n",
        f"    do {{\n        g({read()});\n    }} while (--{read()});\n",
        f"    while (i < 2)\n        h({read()});\n",
        f"    for (;;) {{ if (k({read()})) break; }}\n",
        f"    while (0) {{ }}\n"]
    loop = "".join(rng.sample(loops, rng.randint(1, 3)))
    tail = rng.choice(["", f"    put(&{read()});\n", f"    put({read()});\n", f"    if (a && & {read()}) {{ }}\n", "    asm(\"nop\");\n" if rng.random() < .1 else ""])
    s = f"void {rng.choice(['draw', 'draw', 'walk'])}({sig}) {{\n{decls}{inits}{loop}{tail}}}\n"
    if rng.random() < .05:
        s = s.replace("{\n", "{\n#if 1\n", 1)
    return s


def args(rng):
    return [src(rng), rng.choice(["draw"] * 8 + ["walk", "other"])]


FUNCTIONS = {"loop_params_entry_copy.variants": args}
