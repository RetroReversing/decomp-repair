"""Generators for pointer_scale_repairs (tests/module_diff.py): typed pointers stepped in bytes, with the target's `addiu` immediates."""


def args(rng):
    ind = "    "
    ty = rng.choice(["s32", "s16", "f64", "u16", "void *", "u8", "M2C_UNK"])
    stars = "*" if ty != "void *" else "*"
    ptype = ty if ty != "void *" else "void *"
    size = {"s32": 4, "s16": 2, "f64": 8, "u16": 2, "void *": 4, "u8": 1, "M2C_UNK": 4}[ty]
    where = rng.choice(["local", "param", "extern"])
    n = rng.choice([4, 8, 0x10, 0x50, 0xC, 0x08, 2, 6])
    lines = []
    for _ in range(rng.randint(1, 4)):
        kind = rng.random()
        if kind < .35:
            lines.append(f"{ind}p {rng.choice(['+=', '-='])} {rng.choice([n, hex(n)] * 10 + ['0' + str(n)])};")
        elif kind < .6:
            lines.append(f"{ind}func(a, p + {n});")
        elif kind < .75:
            lines.append(f"{ind}x = p + {n * size};")
        elif kind < .95:
            idx = rng.choice(["i", "foo(i)", "(a->t)", "i + 1", "((Rec *) a)->type"])
            m = rng.choice([size, size * 4, size * 2, 3, 0x10])
            lines.append(f"{ind}y = *(({idx} * {m}) + &D);" if rng.random() < .5 else f"{ind}y = *(({idx} * {m}) + &D) + k * (j);")
        else:
            lines.append(f"{ind}z = x * (p);")
    decl = {"local": f"{ptype} {stars}p;", "param": "", "extern": ""}[where]
    params = f"{ptype} {stars}p, s32 a" if where == "param" else "s32 a"
    pre = f"extern {ptype} {stars}p;\n" if where == "extern" else ""
    pre += f"extern {rng.choice(['s32', 's16', 'u8', 'f64'])} D;\n" if rng.random() < .9 else ""
    src = f"{pre}void f({params}) {{\n{ind}{decl}\n" + "\n".join(lines) + "\n}\n"
    imm = [rng.choice([n, n * size, n // size if n % size == 0 else n, 3, -n])
           for _ in range(rng.randint(0, 3))]
    asm = "\n".join(f"addiu $a1, $a1, {rng.choice([hex(v) if v >= 0 else v, v])}" for v in imm)
    if rng.random() < .05:
        asm += "\naddiu $a1, $a1, 010"
    return [src, rng.choice(["f"] * 9 + ["g"]), asm if rng.random() < .93 else ""]


FUNCTIONS = {"pointer_scale_repairs.variants": args}
