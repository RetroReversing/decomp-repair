"""Generators for stale_load_reread (tests/module_diff.py): a local loaded once through a (char *) cast, used after stores and calls."""


def args(rng):
    ind = "    "
    ty = rng.choice(["u16", "s32", "unsigned char", "u8", "s16", "f32", "foo_t", "unsigned short", "int", "u32"])
    off = rng.choice(["0x4", "8", "0x10", "12", "0x0"])
    ptr = rng.choice(["p", "q", "t"])
    paren = rng.random() < .3
    load = f"*(({ty} *) (((char *) {ptr}) + {off}))"
    lines = [f"{ind}t = {'(' + load + ')' if paren else load};"]
    for _ in range(rng.randint(1, 7)):
        r = rng.random()
        if r < .25:
            lines.append(f"{ind}g = 3;")
        elif r < .4:
            lines.append(f"{ind}func(1, 2);")
        elif r < .5:
            lines.append(f"{ind}if (t == 4) {{")
        elif r < .55:
            lines.append(f"{ind}}}")
        elif r < .6:
            lines.append(f"{ind}{ptr} = 0;")
        elif r < .65:
            lines.append(f"{ind}t = 5;")
        elif r < .7:
            lines.append(f"{ind}x = (s32) g == 1;")
        elif r < .85:
            lines.append(f"{ind}out(t + 1, t);")
        else:
            lines.append(f"{ind}x = t * 0x4C + func2(t);")
    pre = ""
    if rng.random() < .05:
        pre = "#define X 1\n"
    return [f"{pre}void f(char *p, char *q, s32 v) {{\n{ind}s32 t, x;\n" + "\n".join(lines) + "\n}\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"stale_load_reread.variants": args}
