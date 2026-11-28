"""Generators for narrow_quotient_local (tests/module_diff.py): `x = ((e) / K) & 0xFFFF;` into word locals, varied."""
NAMES = ["f", "func_80001000"]


def variants(rng):
    name = rng.choice(NAMES)
    ind = rng.choice(["  ", "    ", "\t"])
    x = rng.choice(["lum", "avg", "t"])
    ops = rng.sample(["r", "g", "b"], 3)
    types = ["s32", "int", "u32", "unsigned int", "unsigned", "u16", "float"]
    lines = [f"{ind}{rng.choice(['s32', 's32', 'int', 'u32', 'u16', 'unsigned'])} {x};"]
    for o in ops:
        lines.append(f"{ind}{rng.choice(types)} {o};")
    expr = rng.choice([f"({ops[0]} + ({ops[1]} + {ops[2]}))", f"({ops[0]} + {ops[1]})", ops[0], f"(({ops[0]} + {ops[1]}) + {ops[2]})",
                       f"({ops[0]} + {x})"])
    k = rng.choice(["3", "3", "5", "10"])
    mask = rng.choice(["0xFFFF", "0xFFFF", "0xffff", "0x0FFFF", "0xFFF"])
    stmt = f"{ind}{x} = ({expr} / {k}) & {mask};"
    if rng.random() < .15:
        stmt = stmt.replace("= (", "= ((", 1).replace(") &", ")) &", 1)
    lines.append(stmt)
    if rng.random() < .3:
        lines.append(f"{ind}{x} = 0;")
    if rng.random() < .3:
        lines.append(stmt.replace(x + " =", x + " =", 1))
    if rng.random() < .05:
        lines.insert(1, "#if 1")
    source = f"void {name}(void)\n{{\n" + "\n".join(lines) + "\n}\n"
    return [source, name if rng.random() < .97 else "zz"]


FUNCTIONS = {"narrow_quotient_local.variants": variants}
