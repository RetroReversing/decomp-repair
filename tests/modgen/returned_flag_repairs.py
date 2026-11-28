"""Generators for returned_flag_repairs (tests/module_diff.py): m2c-style nested ifs storing constants to one flag read by the final return."""
from . import common

NAMES = ["func_80001000", "f"]


def nest(rng, var, depth, indent):
    pad = "    " * indent
    out = []
    if rng.random() < .8:
        out.append(f"{pad}{var} = {rng.choice(['0', '1', '0x2', '-1', '3U'])};")
    if depth:
        out.append(f"{pad}if ({rng.choice(['a', 'b', 'c == 1'])}) {{")
        out += nest(rng, var, depth - 1, indent + 1)
        if rng.random() < .1:
            out.append(f"{pad}}} else {{")
            out.append(f"{pad}    g();")
        out.append(f"{pad}}}")
    if rng.random() < .3:
        out.append(f"{pad}p->x = -p->x;")
    if rng.random() < .05:
        out.append(f"{pad}h({var});")
    return out


def variants(rng):
    name = rng.choice(NAMES)
    var = rng.choice(["var_v0", "ret", "temp_v1"])
    lines = [f"    {rng.choice(['s32', 'int', 'u8'])} {var};"] if rng.random() < .93 else []
    lines += nest(rng, var, rng.randint(0, 3), 1)
    lines.append(f"    return {var};" if rng.random() < .95 else "    return 0;")
    src = "s32 %s(void) {\n%s\n}\n" % (name, "\n".join(lines))
    if rng.random() < .1:
        src += common.c_text(rng, 4)
    return [src, name if rng.random() < .96 else "zz"]


FUNCTIONS = {"returned_flag_repairs.variants": variants}
