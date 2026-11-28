"""Generators for volatile_slot_demotion_repairs (tests/module_diff.py)."""
from . import common


def variants(rng):
    members = [rng.choice(["f32 a, b;", "s32 x;", "u16 y;"])]
    if rng.random() < .8:
        members.append(rng.choice(["u8 pad8[8];", "u8 pad8[4];"]))
    plans = []
    for k in range(rng.randint(1, 3)):
        kind = rng.choice(["s32", "u16 *", "f32 *", "u8"])
        name = ["result", "buffer", "where"][k]
        sep = "" if kind.endswith("*") else " "
        members.append(f"{kind}{sep}volatile {name};" if rng.random() < .3 else f"volatile {kind}{sep}{name};")
        if rng.random() < .4:
            members.append(rng.choice(["u8 padD0[4];", "u8 padD8[4];", "s32 stray;"]))
        plans.append(name)
    if rng.random() < .05:
        members.append("volatile s32 arr[2];")
    lines = ["    struct {"] + ["        " + m for m in members] + ["    } L;", "    s32 i;"]
    for name in plans:
        mode = rng.random()
        if mode < .35:
            lines.append(f"    L.{name} = &L.b;")
        else:
            lines.append(f"    L.{name} = {rng.choice(['first(n)', 'alloc(n)', '3', ''])};")
        if rng.random() < .1:
            lines.append(f"    L.{name} = 2;")
        for _ in range(rng.choice([0, 1, 2])):
            lines.append(f"    use(L.{name});")
        if rng.random() < .05:
            lines.append(f"    if (L.{name} == 1) {{}}")
    if rng.random() < .3:
        lines.append(common.c_text(rng, 2))
    tail = "\n".join(lines) + "\n"
    if rng.random() < .05:
        tail = tail.replace("    } L;\n", "    } L; ")
    src = "void f(s32 n)\n{\n" + tail + "}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"volatile_slot_demotion_repairs.variants": variants}
