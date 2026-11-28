"""Generators for out_call_into_argument (tests/module_diff.py): helper(&v, ...); runs before a call taking v by value."""


def args(rng):
    names = rng.sample(["u", "v", "w", "a", "b"], rng.randint(1, 3))
    stmts = []
    for n in names:
        stmts.append(rng.choice([f"sub(&{n}, &b, &a);", f"sub(&{n}, &c, &a);", f"  sub (& {n}, c);", f"set(&{n});", f"g(&{n}, {n});", f"x = h(&{n});", f"{n} = 1;"]))
    if rng.random() < .2:
        rng.shuffle(stmts)
    order = list(names)
    if rng.random() < .3:
        rng.shuffle(order)
    extra = rng.choice(["", "", ", 3", ", k", ", k + 1", ", f(1)", ", u", ", a"])
    outer = rng.choice([f"n = cross({', '.join(order)}{extra});", f"cross({', '.join(order)}{extra});", f"n.x = cross({', '.join(order)}{extra});",
                        f"return cross({', '.join(order)});", f"if (cross({', '.join(order)})) {{ y = 1; }}"])
    body = "\n    ".join(stmts + [outer])
    if rng.random() < .4:
        body += "\n    " + rng.choice(["after(1);", "m = n;"])
        body += "\n    " + "\n    ".join(rng.sample(stmts, len(stmts) // 2 + 0)) + "\n    " + outer
    asm = "asm(\"nop\");\n    " if rng.random() < .05 else ""
    src = f"void f(void)\n{{\n    {asm}{body}\n}}\n"
    if rng.random() < .1:
        src = src.replace("\n    ", " ")
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"out_call_into_argument.variants": args}
