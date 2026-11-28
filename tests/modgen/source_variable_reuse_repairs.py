"""Generators for source_variable_reuse_repairs (tests/module_diff.py): m2c's `temp = ~var;` followed by uses of the temporary."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ty = rng.choice(["u32", "s32", "u16", "unsigned int", "int"])
    ty2 = ty if rng.random() < .92 else "f32"
    var, temp, ret = rng.choice([("var_a2", "temp_a2", "ret"), ("a", "t", "r"), ("var_v0", "temp_v0", "res")])
    decls = [f"{ty} {var};", f"{ty2} {temp};", f"{ty} {ret};"]
    rng.shuffle(decls)
    value = rng.choice([f"~{var}", f"{var} + 1", f"{var} >> 2", f"({var} << 4)", f"g({var})", f"{var} * {var}", f"{var} + other", f"x"])
    first = f"    {temp} = {value};"
    t = temp
    uses = rng.choice([
        f"    {ret} = (({t} << 8) | (({t} >> 8) & 0xFF)) & 0xFFFF;",
        f"    {ret} = ({t} << 8) & 0xFF00;",
        f"    {ret} = {t} & 0xFF;",
        f"    {ret} = {t} + 1;",
        f"    if ({t}) {{\n        {ret} = {t};\n    }}\n    {ret} = {var} + 2;",
        f"    {ret} = ({t} | {t}) & 0x{rng.randint(1, 255):X}u;",
        f"    foo(&{var});\n    {ret} = {t};",
        f"    {ret} = ({t}) & 3;",
    ])
    lines = ["    " + d for d in decls] + [first, uses]
    if rng.random() < .3:
        lines.insert(rng.randint(2, len(lines) - 1), f"    {var} = 0;")
    if rng.random() < .25:
        lines.append(f"    if ({ret}) {{\n        {temp} = {var};\n    }}")
    if rng.random() < .2:
        lines.append(f"    {ret} = {var};")
    lines.append(f"    return {ret};")
    if rng.random() < .15:
        lines.insert(len(lines) // 2, common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(lines)), name]


FUNCTIONS = {"source_variable_reuse_repairs.variants": variants}
