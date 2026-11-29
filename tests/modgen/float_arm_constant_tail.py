"""Generators for float_arm_constant_tail (tests/module_diff.py): an if/else that sets a float local per arm, used once after the join."""

LITS = ["0.75f", "0.25f", "1.0f", "2.5", "-0.5f", ".5f", "3.f", "1e3f", "0.1", "7"]


def args(rng):
    var = rng.choice(["var_fv0", "x", "k"])
    arms = []
    for i in range(2):
        body = []
        lit = rng.choice(LITS) if rng.random() < .96 else rng.choice(["a", "b + 1.0f", "0.5f + 1"])
        stmts = [f"{var} = {lit};", "idx = n * 4;"]
        if rng.random() < .06:
            stmts.append(rng.choice(["return;", "n++;", "goto out;", "break;", "y = a ? b : c;", "g(n);"]))
        if rng.random() < .05:
            stmts.append(f"{var} = {rng.choice(LITS)};")
        if rng.random() < .5:
            stmts.reverse()
        arms.append("\n".join("        " + s for s in stmts))
    tail = rng.choice([f"result = {var} * table[idx];", f"result = table[idx] * {var};", f"result += {var} * 2.0f;", f"result = {var} * 2.0f;", f"result = {var} * table[idx];",
                       f"result = g({var});", f"result = {var} * {var};", f"result = idx * 2;", f"*p = {var} + table[idx];"])
    decl = rng.choice([f"    f32 {var};"] * 6 + [f"    float {var};"] * 3 + [f"    f64 {var};", ""])
    shown = rng.choice([""] * 9 + [f"    n = {var};\n"])
    else_ = rng.choice(["} else {", "} else {", "}\n    else\n    {"])
    src = ("void f(s32 n, s32 flags) {\n" + decl + "\n    s32 idx;\n    f32 result;\n    if (flags & 4) {\n" + arms[0] + "\n    " + else_ + "\n" + arms[1]
           + "\n    }\n    " + tail + "\n" + shown + "}\n")
    if rng.random() < .1:
        src = src.replace("    f32 result;", "    volatile f32 result;")
    return [src, rng.choice(["f"] * 15 + ["g"]), ""]


FUNCTIONS = {"float_arm_constant_tail.variants": args}
