"""Generators for global_pointer_run_repairs (tests/module_diff.py): a local copy of a global pointer and a run re-reading the global."""


def run(rng, g, x):
    lines = []
    for _ in range(rng.randint(2, 6)):
        k = rng.random()
        if k < .4:
            lines.append(f"    {g}->a{rng.randint(0, 3)} = {rng.randint(0, 9)};")
        elif k < .6:
            lines.append(f"    {g}->b += {g}->c;")
        elif k < .7:
            lines.append(f"    {rng.choice(['foo', 'bar'])}({g});")
        elif k < .75:
            lines.append(f"    {x} = {g};")
        elif k < .8:
            lines.append(f"    {g} = 0;")
        elif k < .85:
            lines.append("    return;")
        elif k < .9:
            lines.append(f"    if ({g}) {{ {g}->z = 1; {g}->y = 2; {g}->w = 3; }}")
        else:
            lines.append(f"    {x}->d = {g}->e;")
    return lines


def args(rng):
    g = rng.choice(["D_800EDA8C", "gp"])
    x = rng.choice(["n", "p"])
    decl = [f"    Foo *{x};"] if rng.random() < .9 else []
    if rng.random() < .1:
        decl.append(f"    Bar {g};")
    body = decl + ([f"    {x} = {g};"] if rng.random() < .9 else []) + run(rng, g, x)
    if rng.random() < .5:
        body += ["    while (i < 3) {", *run(rng, g, x), "    }"]
    if rng.random() < .15:
        body += ["    do {", *run(rng, g, x), "    } while (0);"]
    src = f"extern Foo *{g};\nvoid f(void) {{\n" + "\n".join(body) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"global_pointer_run_repairs.variants": args}
