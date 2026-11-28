"""Generators for float_chain_stage: float locals assigned from left-leaning chains of binary operations."""
OPS = ["*", "/", "+", "-"]
OPERANDS = ["a", "b", "30.0f", "15.0f", "p->f", "x[2]", "1e-5f", "-c", "f(a)", "v", "d", "(e)", "a ? b : c", "1.5f"]


def chain(rng, name):
    n = rng.randint(1, 4)
    expr = rng.choice(OPERANDS[:6])
    for _ in range(n):
        expr = rng.choice([f"({expr})", expr]) if rng.random() < .5 else expr
        expr = f"{expr} {rng.choice(OPS)} {rng.choice(OPERANDS if rng.random() < .15 else OPERANDS[:7])}"
    if rng.random() < .5:
        expr = f"({expr})"
    return expr


def args(rng):
    names = ["v", "w", "scale"]
    decl = rng.choice(["f32", "float", "f64", "double"]) if rng.random() < .93 else "s32"
    lines = [f"    {decl} {', '.join(names[:rng.randint(1, 3)])};"]
    if rng.random() < .08:
        lines.append("    volatile f32 vv;")
    for _ in range(rng.randint(1, 4)):
        nm = rng.choice(names)
        k = rng.random()
        if k < .75:
            lines.append(f"    {nm} = {chain(rng, nm)};")
        elif k < .85:
            lines.append(f"    if (a)\n        {nm} = {chain(rng, nm)};")
        else:
            lines.append(f"    {nm} = {rng.choice(['a / b', f'{nm} * 2.0f * a', 'a++ + b + c', 'x == y'])};")
    src = "void func_80001(void) {\n" + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"float_chain_stage.variants": args}
