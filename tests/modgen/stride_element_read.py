"""Generators for stride_element_read (tests/module_diff.py)."""
from . import common


def read(rng, table, index):
    ty = rng.choice(["s32", "u32", "int", "s16", "u16", "short", "u8"] if rng.random() < .1 else ["s32", "u32", "s32", "int"])
    stride = rng.choice(["2", "2", "1", "4", "2"])
    if rng.random() < .5:
        inner = f"({index} * {stride}) + {table}"
    else:
        inner = f"{table} + ({index} * {stride})"
    sp = rng.choice(["", " "])
    return f"*({ty}{sp}*)({inner})"


def variants(rng):
    tables = ["steps", "tab"]
    decls = []
    for t in tables:
        if rng.random() < .8:
            decls.append(rng.choice(["extern char %s[];", "extern u8 %s[];", "extern s8 %s [ ] ;", "extern unsigned char %s[];", "extern u16 %s[];", "extern int %s;"]) % t)
    body = []
    for _ in range(rng.randint(1, 4)):
        t = rng.choice(tables)
        r = read(rng, t, rng.choice(["i", "gStep", "j"]))
        body.append(rng.choice([f"if (pad & {r}) {{ i++; }}", f"x = {r};", f"x = {r} + 1;", f"use(&{r});", f"y = & {r};", f"{r} = 0;", f"{r} += 1;", f"{r}++;",
                                f"x = z & &{r};", f"if ({r} == 3) {{ i++; }}", f"x = {r} == 2;", f"g({t});"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "step" if rng.random() < .95 else "none"
    src = "\n".join(decls) + "\nextern s32 gStep;\n\nvoid step(u16 pad) {\n    " + "\n    ".join(body) + "\n}\n"
    return [src, name]


FUNCTIONS = {"stride_element_read.variants": variants}
