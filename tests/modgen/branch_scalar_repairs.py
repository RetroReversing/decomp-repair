"""Generators for branch_scalar_repairs.variants: scalar locals assigned (`=`, `+=`) inside straight-line braced `if`/`else` arms, sometimes
live out of the arm or carried in, in functions that may also hold loops and switches."""
from modgen.wave21a_common import ARCHES, expr, finish, header, pick_name


def arm(rng, names, v):
    out = []
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < .35:
            out.append(f"{v} = {expr(rng, names)};")
        elif r < .5:
            out.append(f"{v} += {rng.choice(names)};")
        elif r < .65:
            out.append(f"{v} -= 1;")
        elif r < .85:
            out.append(rng.choice([f"show({v}, 1);", f"note({v});", f"r = pick({v}, 1);", f"put({v});", f"tick({v}, {v});"]))
        elif r < .93:
            out.append(f"{rng.choice(names)} = {v} + 1;")
        else:
            out.append(rng.choice([f"s.{v} = 1;", "return;", "while (x) { x--; }", f"{v} == 1;"]))
    return "\n".join(out)


def src(rng):
    names = ["a", "b", "c", "r"]
    types = {k: rng.choice(["s32", "s32", "int", "u32"]) for k in names}
    decl = "".join(f"  {types[k]} {k};\n" for k in names)
    body = []
    if rng.random() < .5:
        body.append(rng.choice(["a = 1;", "a = x;", "b = 2;", "c = a;"]))
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(["a", "b", "c"])
        e = ""
        if rng.random() < .6:
            e = " else {\n" + arm(rng, names, rng.choice(["a", "b", "c"])) + "\n}"
        stmt = f"if ({rng.choice(['x', 'a', 'x > 1', 'r'])}) {{\n{arm(rng, names, v)}\n}}{e}"
        body.append(stmt)
        if rng.random() < .5:
            body.append(rng.choice([f"note({v});", f"r = {v};", f"put({v});", f"{v} = 0;", "a++;"]))
    if rng.random() < .15:
        body.append("while (x) {\n" + arm(rng, names, "a") + "\n}")
    if rng.random() < .1:
        body.append("switch (x) {\ncase 1:\na = 2;\nbreak;\ndefault:\nb = 1;\n}")
    text = f"void h(s32 x) {{\n{decl}" + "\n".join(body) + "\n}\n"
    if rng.random() < .04:
        text = text.replace("{\n", "{\n  s32 __repair_branch_a_0;\n", 1)
    return finish(rng, text)


def args(rng):
    return [src(rng), pick_name(rng), header(rng, always=("show", "put", "note", "pick", "tick")), rng.choice(ARCHES)]


FUNCTIONS = {"branch_scalar_repairs.variants": args}
