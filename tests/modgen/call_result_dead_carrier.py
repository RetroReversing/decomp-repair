"""Generators for call_result_dead_carrier: `p = table; angle = measure(x, y) + 0x800;` (either order) with dead integer locals,
and one-use scratch statements `bit = random() & 2; e->flag = bit * 0x10;`."""
NAME = "func_80001234"


def variants(rng):
    ty = rng.choice(["s32"] * 6 + ["int", "long"])
    names = ["shade", "angle", "bit", "keep", "n"]
    decls = []
    ints = [n for n in names if rng.random() < .85]
    if ints:
        if rng.random() < .4:
            decls.append(f"    {ty} {', '.join(ints)};")
        else:
            decls += [f"    {rng.choice([ty, ty, 's32'])} {n};" for n in ints]
    decls.append(f"    {rng.choice(['void *', 's16 ', 'u8 *'])}p;")
    body = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        call = rng.choice(["measure(x, y)", "measure(x, y)", "g(h(x))", "measure(angle)", "measure((x))"])
        c = rng.choice(["+ 0x800", "- 4", "+ 10", "+ x", "+0x10"])
        a = rng.choice(["table", "&table", "& table", "D_80001000", "angle"])
        if k < .3:
            body.append(f"    p = {a};\n    {rng.choice(names)} = {call} {c};")
        elif k < .5:
            body.append(f"    {rng.choice(names)} = {call} {c};\n    p = {a};")
        elif k < .7:
            body.append(f"    bit = random() & 2;\n    e->flag = bit * 0x10;")
        elif k < .8:
            body.append(f"    {rng.choice(names)} = x * 2;\n    {rng.choice(['y', 'e->v', 'bit'])} = {rng.choice(names)} + 1;")
        elif k < .87:
            body.append(f"    {rng.choice(names)} = 0;")
        elif k < .93:
            body.append(f"    use({rng.choice(names)}, &{rng.choice(names)});")
        else:
            body.append(f"    {rng.choice(['while (x) {', 'for (;;) {', 'if (x) {'])}\n    " + rng.choice(
                [f"p = table;\n    angle = measure(x, y) + 0x800;", "bit = random() & 2;\n    e->flag = bit * 0x10;"]) + "\n    }")
    src = f"void {NAME}(void) {{\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n}\n"
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"call_result_dead_carrier.variants": variants}
