"""Generators for stored_compare_readback (tests/module_diff.py): `L = t;` followed by statements and an `if` that reads `t`
(tests/test_stored_compare_readback.py), the field spelled as a cast, `M2C_FIELD` or `->`, plus the dead-copy scaffolding."""
from .common import mutate

TYPES = ["s32", "u8", "s16", "u32", "u16"]
SIZE = {"s32": 4, "u32": 4, "u8": 1, "s16": 2, "u16": 2}


def field(rng, base, kind, off, style):
    if style == 0:
        return f"(*({kind} *)((s8 *){base} + {hex(off)}))"
    if style == 1:
        return f"*({kind} *)((s8 *){base} + {off})"
    if style == 2:
        return f"M2C_FIELD({base}, {kind} *, {hex(off)})"
    if style == 3:
        return f"*({kind} *)((u8 *)({base}) + {hex(off)})"
    return f"{base}->m{off}"


def args(rng):
    kind = rng.choice(TYPES)
    style = rng.choice([0, 0, 1, 2, 3, 4])
    off = rng.choice([4, 8, 0x34, 0x71])
    base = rng.choice(["p", "arg0"])
    other_base = rng.choice(["q", base, base])
    local = rng.choice(["t", "t", "v0"])
    lvalue = field(rng, base, kind, off, style)
    dead = rng.random() < .25
    lines = [f"{local} = {field(rng, base, kind, off, style)} + 1;"]
    if dead:
        lines.append("if (0)\n    {\n        copy = %s;\n        do { goto lab_1; } while (0);\n    }" % rng.choice([local] * 6 + ["x"]))
        lines.append(f"{lvalue} = copy;")
    else:
        lines.append(f"{lvalue} = {local};")
    for _ in range(rng.randint(0, 3)):
        k = rng.random()
        if k < .5:
            ok = rng.choice(TYPES)
            ooff = off + rng.choice([-8, -4, -1, 0, 1, 2, 4, 8, 16, 0x20, 0x40])
            lines.append(f"{field(rng, other_base, ok, max(ooff, 0), rng.choice([style, style, 0, 2, 4]))} = {rng.choice(['0', 'x', 'x + 1'])};")
        elif k < .85:
            lines.append(rng.choice(["x = 3;", "x = x + 1;", "x = y + 1;", "y = 2;", "x = " + field(rng, base, "u8", 0x73, style) + ";"]))
        else:
            lines.append(rng.choice([f"{local} = 2;", f"{base} = 0;", "x++;", "other();", "x = f(y);", "y = *z;"]))
    cond = rng.choice([f"{local} >= 0x3D"] * 4 + [f"{local} != 0", f"{local} + 1 > x", f"{local}->a", f"{local}[1]", f"g({local})", f"{local}++", "x < 3"])
    lines += [f"if ({cond}) {{", "    other(0x5E);", "}"]
    decl = [f"{kind if rng.random() < .88 else rng.choice(TYPES)} {local};", "s32 x;", "s32 y;"]
    if dead:
        decl.append(f"{kind} copy;")
        lines.insert(0, "lab_1:\n    {")
        lines.insert(2, "}")
    body = "\n".join("    " + l for l in decl + [""] + lines)
    typed = ""
    if style == 4:
        typed = "typedef struct { s32 m4; u8 m8; s32 m52; u8 m113; } Obj;\n"
        if rng.random() < .3:
            typed += "typedef struct { u32 m4; u16 m8; } Other;\n"
    ptr = "Obj *p, Obj *q, Obj *arg0" if style == 4 else "void *p, void *q, void *arg0"
    src = f"{typed}void func({ptr}) {{\n{body}\n}}\n"
    if style == 4:
        for o, n in ((0x34, "m52"), (0x71, "m113"), (8, "m8"), (4, "m4")):
            src = src.replace(f"->m{o}", f"->{n}")
    src = mutate(rng, src, [("s32 t;", "u32 t;"), ("void func", "static void func"), ("    s32 x;\n", "    union { s32 a; } x;\n"), ("(s8 *)", "(char *)")], rounds=(0, 0, 0, 1))
    return [src, rng.choice(["func"] * 30 + ["nope"])]


FUNCTIONS = {"stored_compare_readback.variants": args}
