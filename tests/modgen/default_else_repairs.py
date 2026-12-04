"""Generators for default_else_repairs (tests/module_diff.py): `x = 0; if (c) { x = f(); }` and its `else` inverse."""
from modgen.common import c_text


def variants(rng):
    x = rng.choice(["x", "len", "pick", "a3"])
    out = []
    for _ in range(rng.randint(1, 3)):
        k = rng.random()
        if k < .55:
            d = rng.choice(["0", "0xA0", "-1", "y", "n * 4", "n + 1", "f(n)", "x++", "x"])
            cond = rng.choice(["c", "c != 0xFF", "n > 0x100", f"{x} > 1", "g(n)", "n == 1"])
            brace = rng.choice(["{", "{", "\n    {"])
            body = rng.choice([[f"{x} = f();"], [f"{x} = {x} + 1;"], [f"{x} = 4;", "h();"], ["h();"], [f"{x} = n;"],
                               ["if (q) {", f"    {x} = 1;", "}"], [f"{x} == 2;"]])
            if rng.random() < .15:
                out += ["{", "  t();", f"  {x} = {d};", "}"]
            else:
                out.append(f"{x} = {d};")
            out.append(f"if ({cond})" + (" " if brace == "{" else "") + brace)
            out += ["  " + b for b in body] + ["}"]
            if rng.random() < .15:
                out += ["else", "{", "  z();", "}"]
        elif k < .85:
            out += ["if (c)" + rng.choice([" {", "\n{"]), "  a();", "}"] if rng.random() < .8 else ["a();"]
            out += ["else", "{", f"  {x} = {rng.choice(['0', '7', 'y', 'n * 2'])};", "}"] if rng.random() < .8 else ["} else {", f"  {x} = 0;", "}"]
        else:
            out.append(c_text(rng, 4).replace("\n", " "))
    src = "void fn(s32 n)\n{\n  s32 " + x + ";\n" + "\n".join("  " + l for l in out) + "\n}\n"
    if rng.random() < .25:
        src = src.replace("\n  ", "\n")
    return [src, "fn" if rng.random() < .95 else "gn"]


FUNCTIONS = {"default_else_repairs.variants": variants}
