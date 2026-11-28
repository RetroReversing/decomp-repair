"""Generators for loop_address_hoist_repairs (tests/module_diff.py): repeated `&global` arguments in loops, goto loops and plain code."""
from .wave3_m_common import func

SYMS = ["D_80001000", "D_80002000", "gVar", "tbl"]
TYPES = ["s32", "u8", "f32", "extern_struct", "volatile s32", "struct Foo"]


def _call(rng, sym):
    pre = rng.choice(["    ", "    ", "        "])
    args = [rng.choice(["a", "1", "x"]) for _ in range(rng.randint(0, 2))]
    args.insert(rng.randint(0, len(args)), rng.choice([f"&{sym}", f"&{sym}", f"& {sym}", f"&{sym}[1]", f"*&{sym}"]))
    return f"{pre}{rng.choice(['foo', 'bar'])}({', '.join(args)});"


def _block(rng, syms, depth=0):
    out = []
    for _ in range(rng.randint(2, 4)):
        k = rng.random()
        if k < .62 or depth > 1:
            out.append(_call(rng, rng.choice(syms)))
        elif k < .7:
            out.append(rng.choice(["    x = 1;", "    y = x + 1;", "    return;", "    goto out;"]))
        elif k < .8:
            out.append("    while (i < 3) {\n" + "\n".join(_block(rng, syms, depth + 1)) + "\n    }")
        elif k < .87:
            out.append("    do {\n" + "\n".join(_block(rng, syms, depth + 1)) + "\n    } while (i < n);")
        elif k < .93:
            out.append("    for (i = 0; i < 3; i++) {\n" + "\n".join(_block(rng, syms, depth + 1)) + "\n    }")
        else:
            lab = rng.choice(["loop", "again", "default"])
            out.append(f"{lab}:\n" + "\n".join(_block(rng, syms, depth + 1)) + f"\n    if (x) {{\n        goto {lab};\n    }}")
    return out


def variants(rng):
    syms = rng.sample(SYMS, 1 if rng.random() < .75 else 2)
    decls = ""
    for s in syms:
        t = rng.choice(TYPES)
        if t == "extern_struct":
            t = "u16"
        if rng.random() < .96:
            decls += f"extern {t} {s};\n"
    body = "\n".join(_block(rng, syms))
    if rng.random() < .07:
        body = f"    s32 {rng.choice(syms)};\n" + body
    if rng.random() < .03:
        body += "\n    hoist_x = 1;"
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [decls + func(rng, body), name]


FUNCTIONS = {"loop_address_hoist_repairs.variants": variants}
