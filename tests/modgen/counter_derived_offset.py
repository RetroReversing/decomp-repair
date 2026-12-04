"""Generators for counter_derived_offset (tests/module_diff.py): `for (i = 0; ...; i++, offset += K)` walks and m2c's do-while twins."""

TYPES = ["s32", "s32", "u32", "int", "unsigned int", "u16", "s16", "M2C_UNK", "char"]


def for_form(rng):
    i, off = rng.choice([("i", "offset"), ("idx", "off"), ("i", "i")]) if rng.random() < .05 else rng.choice([("i", "offset"), ("idx", "off"), ("n2", "step")])
    k = rng.choice(["4", "4", "8", "2", "12", "0x10", "3", "1", "4u", "16L", "0x1F", "4", "8", "0", "010"])
    counter_step = rng.choice([f"{i}++", f"{i}++", f"++{i}", f"{i} += 1", f"{i} = {i} + 1"] if rng.random() < .93 else [f"{i}--"])
    parts = [counter_step, f"{off} += {k}"]
    if rng.random() < .5:
        parts.reverse()
    decl_t = rng.choice(["s32", "u32", "int", "unsigned int", "u16", "s16", "char"])
    lines = ["void f(s32 n, char **table, u8 five)", "{", f"    s32 {i};", "    char *p;", f"    {decl_t} {off} = 0;"]
    lines += [f"    for ({i} = 0; {i} < n; {', '.join(parts)})", "    {"]
    for _ in range(rng.randint(1, 3)):
        lines.append("        " + rng.choice([f"p = *((char **) (((char *) table) + {off}));", f"p = table[{off}];", f"g({off});", f"five = {off};"]))
    if rng.random() < .2:
        lines.append("        " + rng.choice([f"{i} = 5;", f"{off}++;", f"q = &{off};", "p = 0;", f"g({off}, {i});"]))
    lines.append("    }")
    if rng.random() < .2:
        lines.append(f"    return {off};")
    lines.append("}")
    return "\n".join(lines) + "\n"


def wrapped(rng):
    inner = rng.choice(["    do {\n        x = 1;\n    } while (0);\n", "    do {\n        if (a) break;\n    } while (0);\n", "    do {\n        lbl: x = 1;\n    } while (0);\n", ""])
    return inner


def m2c_form(rng):
    c, o = rng.choice([("var_s0", "var_s1"), ("var_v0", "var_a1")])
    k = rng.choice(["4", "8", "2", "1", "12", "0x10", "65536", "70000", "010", "4U"])
    ct = rng.choice(["s32", "u32", "int", "M2C_UNK", "u8", "unsigned int"])
    ot = rng.choice(["s32", "u32", "int", "u16", "M2C_UNK32"])
    steps = [f"{c} += 1;", f"{o} += {k};"]
    if rng.random() < .5:
        steps.reverse()
    lines = ["void g(s32 n, char **table)", "{", f"    {ct} {c};", f"    {ot} {o};"]
    if rng.random() < .8:
        lines.append(f"    {c} = 0;")
    if rng.random() < .85:
        lines.append(f"    {o} = 0;")
    if rng.random() < .1:
        lines.append("    foo:")
    lines.append("    do {")
    for _ in range(rng.randint(0, 3)):
        lines.append("        " + rng.choice([f"x = table[{o}];", f"y = *(char *) ((char *) table + {o});", f"z = {c};", f"{o} = 2;", f"w = {o} + {o};", "q = 0;", "goto foo;"]))
    lines += ["        " + s for s in steps]
    lines.append(f"    }} while ({c} < n);")
    if rng.random() < .2:
        lines.append(f"    r = {o};")
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    src = rng.choice([for_form, for_form, m2c_form])(rng)
    if rng.random() < .3:
        src = src.replace("    for (", wrapped(rng) + "    for (", 1)
    return [src, rng.choice(["f", "g"] if "void g" in src else ["f"]) if rng.random() < .97 else "nope"]


FUNCTIONS = {"counter_derived_offset.variants": args}
