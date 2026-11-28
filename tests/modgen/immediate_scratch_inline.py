"""Generators for immediate_scratch_inline (tests/module_diff.py): `y = E; b = y * h;` scratch chains in straight-line code."""


def variants(rng):
    ind = rng.choice(["    ", "\t"])
    kind = rng.choice(["f32", "s32", "float", "u8", "unsigned int"])
    y = rng.choice(["y", "scratch"])
    outs = ["b", "c", "d"]
    decl = [f"{ind}{kind} {y}, b;", f"{ind}{kind} c;", f"{ind}{kind} d, *p;"]
    if rng.random() < .1:
        decl[0] = f"{ind}{kind} {y} = 1, b;"
    if rng.random() < .1:
        decl.insert(0, f"{ind}{kind} q = 3;")
    out = list(decl)
    exprs = ["(x - k) + (r + r) - s", "x", "a[2]", "r * 3", "x - 1", "f(x)", f"{y} + 1", "k->m", "(x)"]
    for n in outs[:rng.randint(1, 3)]:
        value = rng.choice(exprs[:5] * 3 + exprs)
        out.append(f"{ind}{y} = {value};")
        if rng.random() < .1:
            out.append(f"{ind}z = 2;")
        use = rng.choice([f"{n} = {y} * h2;", f"{n} = {y};", f"{n} = {y} + {y};", f"{n} = h2 * {y};", f"g({y});", f"{n} = x + 1;",
                          f"x = {y} + 2;", f"{n} = ({y} == 2);", f"p->{y} = {y};"])
        out.append(f"{ind}{use}")
        if rng.random() < .25:
            out.append(f"{ind}{n}2 = {y};")
    if rng.random() < .1:
        out.append(f"{ind}for (;;) {{ }}")
    src = "void f(f32 x, f32 k, f32 r, f32 s, f32 h2)\n{\n" + "\n".join(out) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"immediate_scratch_inline.variants": variants}
