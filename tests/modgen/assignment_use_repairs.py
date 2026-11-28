"""Generators for assignment_use_repairs (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "update", "f"]
VALUES = ["*(s32 *)((char *)arg0 + 0)", "arg1 + arg3", "M2C_FIELD(arg0, s32 *, 0x80)", "g(arg0)", "arg0 * 2", "temp_s1 + 1", "arg1 + 0x10", "D_80000000"]
STMTS = ["arg0->x = 1;", "*arg2 = 5;", "h();", "arg1 = 3;", "z++;", "q = 2;", "arg3 += 1;"]


def block(rng, var, indent):
    pad = " " * indent
    out = []
    out.append(f"{pad}{var} = {rng.choice(VALUES)};")
    for _ in range(rng.randint(0, 3)):
        out.append(f"{pad}{rng.choice(STMTS)}" if rng.random() < .9 else f"{' ' * (indent + 2)}{rng.choice(STMTS)}")
    use = rng.choice([f"if ({var}) {{", f"g(temp_s0 + D, {var});", f"{var} = 2;", f"x = {var} + 1;", f"return {var};", f"{var}++;"])
    out.append(f"{pad}{use}")
    if use.endswith("{"):
        out.append(f"{pad}  y();")
        out.append(f"{pad}}}")
    return out


def function(rng, name):
    vs = ["temp_a0", "temp_s1", "temp_v0"]
    decls = [f"s32 {v};" for v in vs if rng.random() < .85]
    lines = []
    for _ in range(rng.randint(1, 2)):
        lines += block(rng, rng.choice(vs), 2)
    if rng.random() < .2:
        lines.insert(rng.randint(0, len(lines)), common.c_text(rng, 4))
    return "void %s(void *arg0, s32 arg1) {\n  %s\n%s\n}\n" % (name, " ".join(decls), "\n".join(lines))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"assignment_use_repairs.variants": variants}
