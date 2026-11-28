"""Generators for last_use_shift_in_place (tests/module_diff.py): table lookups reading a bit window twice, in and out of loops, with macros and volatiles."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    x = rng.choice(["x", "bits", "w"])
    decl = rng.choice(["u32", "s32", "unsigned int", "u16", "int"])
    lines = [f"    {rng.choice(['a', 'b'])} = t[{x} & 0x3FF];"]
    lines.append(f"    c = t[({x} {rng.choice(['>>', '>>', '<<'])} {rng.choice(['10', '0x4', '2'])}) & m];")
    k = rng.random()
    if k < .3:
        lines.append(f"    {x} = next();")
    elif k < .5:
        lines.append(f"    y = {x} + 1;")
    elif k < .6:
        lines.append(f"    {x} == 3;")
    if rng.random() < .3:
        lines.insert(0, f"    {x} = peek();")
    body = "\n".join(lines)
    k = rng.random()
    if k < .25:
        body = f"    while (n--) {{\n{body}\n    }}"
    elif k < .4:
        body = f"    do {{\n{body}\n    }} while (n);"
    elif k < .5:
        body = f"    for (i = 0; i < n; i++) {{\n{body}\n    }}\n    {x} = 0;"
    elif k < .55:
        body = f"    while (n--) {{\n    {x} = 1;\n{body}\n    }}"
    extra = rng.choice(["", "", "    s32 *p = &x;\n", "    u32 k;\n", "    volatile u32 v;\n"])
    macro = rng.choice(["", "", "", f"#define PEEK(q) ({x} + q)\n"])
    params = rng.choice(["s32 n", f"s32 n, u32 {x}"])
    src = f"{macro}void {name}({params}) {{\n    {decl} {x};\n    s32 a, b, c, i, y;\n{extra}{body}\n}}\n"
    return [src, name]


FUNCTIONS = {"last_use_shift_in_place.variants": args}
