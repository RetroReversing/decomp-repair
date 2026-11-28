"""Generators for shifted_operand_locals: `((u32)(x * x) >> 12) + ((u32)(y * y) >> 12)` statements over integer parameters and locals."""
NAME = "func_80001234"


def _operand(rng, names):
    a, b = rng.choice(names), rng.choice(names)
    expr = rng.choice([f"{a} * {b}", f"{a} + {b}", f"{a} * {a}", f"({a} - {b})", f"{a}", f"{a} << 2", f"{a} * {b} + 1"] * 3 + [f"g({a})", f"{a} * q"])
    cast = rng.choice(["(u32)", "(u32)", "(s32)", "(int)", "(unsigned int)", "(unsigned)", ""])
    amount = rng.choice(["12", "0x10", "8", "3"])
    pad = rng.choice(["", " ", "  "])
    inner = f"({expr})" if rng.random() < .9 else expr
    return f"({cast}{pad}{inner} >> {amount})" if rng.random() < .93 else f"({cast}{inner}) >> {amount}"


def variants(rng):
    names = ["x", "y", "a", "t"]
    ty = rng.choice(["s32", "u32", "int", "unsigned int", "s16"])
    params = f"{ty} x, {rng.choice(['s32', 'u32'])} y"
    locs = [f"    {rng.choice(['s32', 'u32', 'int'])} a;"]
    if rng.random() < .7:
        locs.append(f"    {rng.choice(['s32', 'u32'])} t;")
    stmts = []
    for _ in range(rng.randint(1, 3)):
        n = rng.randint(1, 3)
        ops = [_operand(rng, names) for _ in range(n)]
        joiner = rng.choice([" + ", " + ", " - ", " | "])
        expr = joiner.join(ops)
        stmts.append(rng.choice([f"    return f({expr});", f"    a = {expr};", f"    t = {expr};", f"    g({expr});",
                                 f"    return f({expr});", f"    a = {expr};", f"    return {expr};", f"    a = t = {expr};", f"    if (a) {{\n        a = {expr};\n    }}", f"    a++; r = {expr};"]))
    if rng.random() < .1:
        stmts.append("    p = &a;")
    if rng.random() < .05:
        stmts.append("    volatile int v;")
    src = f"u32 {NAME}({params}) {{\n" + "\n".join(locs) + "\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .04:
        src = src.replace("a;", "a, a2;", 1)
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"shifted_operand_locals.variants": variants}
