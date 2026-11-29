"""Generators for coordinate_assignment_order: the `__repair_coord_*` scope shape (with suffixed repeats), flags in all spellings, and
shape changes that decline."""
from .masked_object_offset import FLAGS, GOOD

HEADERS = ["", "", "", "", "", "", "", "", "typedef volatile unsigned int u32;", "#define __repair_coord_x other", "#define u16 short", "typedef volatile unsigned short u16;", None]


def scope(rng, suffix):
    s = suffix
    off, base, x, y = (f"__repair_coord_{n}{s}" for n in ("offset", "base", "x", "y"))
    first = f"{x} = (u16 *)({off} + {base});"
    second = f"{y} = (u16 *)({base} + {off});"
    if rng.random() < .04:
        second = second.replace(f"{base} + {off}", f"{base} + effect()")
    if rng.random() < .03:
        first = first.replace(f"{off} + {base}", f"{base} + {off}")
    wrap = f"do {{ {first} }} while (0);" if rng.random() < .93 else first
    q = "volatile " if rng.random() < .03 else ""
    return (f"    {{ {q}u32 {off}, {base}; u16 *{x}, *{y};\n      {off} = (u32){rng.choice(['index * 4', 'index', 'i'])}; {base} = (u32){rng.choice(['coords', 'tab'])};\n"
            f"      {wrap}\n      {second}\n      draw(*{x}, {y}[1]); }}")


def source(rng):
    sites = [scope(rng, rng.choice(["", "", "_1", "_2", "_12"])) for _ in range(rng.randint(1, 3))]
    pre = rng.choice([""] * 14 + ["#include \"x.h\"\n", "#define __repair_coord_offset 1\n"])
    return f"{pre}void f(void) {{\n" + "\n".join(sites) + "\n}\n"


def args(rng):
    a = [source(rng), rng.choice(["f"] * 12 + ["nope"])]
    r = rng.random()
    if r < .06:
        return a
    a.append(rng.choice(HEADERS))
    if r < .12:
        return a
    a.append(rng.choice(GOOD) if rng.random() < .6 else rng.choice(FLAGS))
    return a


FUNCTIONS = {"coordinate_assignment_order.variants": args}
