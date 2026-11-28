"""Generators for loaded_pointer_reuse_repairs (tests/module_diff.py): a local assigned from a pointer field, the same field
loaded again inside later single-line statements, loops and blocks around them."""


def load(base, off):
    return f"(*((void **) (((char *) {base}) + {off})))"


def args(rng):
    ind = "    "
    off = rng.choice(["0x6C", "108", "0x20", "0x6c"])
    base0 = rng.choice(["obj", "a0", "o->x"])
    lines = [f"{ind}{rng.choice(['temp_s0', 'ptr'])} = *((void **) (((char *) {base0}) + {off}));"]
    p = lines[0].split("=")[0].strip()
    depth = 0
    for _ in range(rng.randint(1, 7)):
        r = rng.random()
        o = off if rng.random() < .85 else rng.choice(["0x70", "0x6C", "0x6c"] + ["010"] * (rng.random() < .03))
        other = rng.choice(["other", "a1", "temp_s1", p, "q"] if rng.random() < .9 else ["f(a)", "*q"])
        pad = ind * (1 + depth)
        if r < .35:
            lines.append(f"{pad}*(s32 *)((char *) {load(other, o)} + 0x24) = v;")
        elif r < .45:
            lines.append(f"{pad}x = *(s32 *)((char *) {load(other, o)} + 0x28);")
        elif r < .5:
            lines.append(f"{pad}{p} = foo;")
        elif r < .55:
            lines.append(f"{pad}use({p});")
        elif r < .6:
            lines.append(f"{pad}while (n--) {{")
            depth += 1
        elif r < .65:
            lines.append(f"{pad}if (c) {{")
            depth += 1
        elif r < .7 and depth:
            depth -= 1
            lines.append(f"{ind * (1 + depth)}}}")
        elif r < .72:
            lines.append(f"{pad}g(&{p});")
        elif r < .76:
            lines.append(f"{pad}if (x) y = {load(other, o)};")
        elif r < .8:
            lines.append(f"{pad}{p} = *((void **) (((char *) {other}) + {o}));")
        elif r < .84:
            lines.append(f"{pad}void *{p};")
        else:
            lines.append(f"{pad}y = {load(other, o)} == 0;")
    lines += [ind * d + "}" for d in range(depth, 0, -1)]
    pre = ("    void *" + p + ";\n") if rng.random() < .3 else ""
    return [f"void f(char *a0, void *obj) {{\n{pre}" + "\n".join(lines) + "\n}\n", rng.choice(["f"] * 9 + ["g"]), ""]


FUNCTIONS = {"loaded_pointer_reuse_repairs.variants": args}
