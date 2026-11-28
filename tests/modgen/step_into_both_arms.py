"""Generators for step_into_both_arms (tests/module_diff.py): a cursor step in front of an if/else."""


def variants(rng):
    out = []
    for _ in range(rng.randint(1, 4)):
        v = rng.choice(["tri", "p", "i"])
        step = rng.choice([f"{v}++;", f"{v}--;", f"{v} += 4;", f"{v} -= n;", f"{v} *= 2;", f"{v} += 1 ;", f"{v}++ ;"])
        ind = rng.choice(["    ", "  ", "\t", ""])
        cond = rng.choice(["over && !isMA", f"{v} > 3", f"x[{v}] == 1", "(a || b)", "f(c)", "a /* ) */"])
        els = rng.choice([" else {", " else {", "else {", " else if (z) {", " /* c */ else {", ""])
        out.append(f"{ind}{step}\n{ind}if ({cond}) {{\n{ind}    scale();\n{ind}}}{els}\n{ind}    shift();\n{ind}}}")
        out.append(rng.choice(["    other();", "    // x;", ""]))
    src = rng.choice(["void fn(void)\n{\n", "void fn(void) {\n", "int g;\nvoid fn(void)\n{\n"]) + "\n".join(out) + "\n}\n"
    return [src, "fn" if rng.random() < .95 else "none"]


FUNCTIONS = {"step_into_both_arms.variants": variants}
