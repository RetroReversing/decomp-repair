"""Generators for shared_sum_local: `local + literal` written three or more times in one block, as whole values or in parentheses."""


def args(rng):
    v = rng.choice(["y0", "base", "n"])
    num = rng.choice(["1", "2", "0x10", "4u"])
    ty = rng.choice(["s32", "int", "u16", "s16"] * 3 + ["f32", "float"])
    decl = rng.choice([f"{ty} {v};"] * 8 + [f"{ty} k, {v};", f"{ty} *{v};", ""])
    forms = ["p->y = {v} + {n};", "q->y = dy + ({v} + {n});", "r->y = ({v} + {n});", "x = foo({v} + {n});", "s = {v} + {n} + 3;",
             "t = {v} + 7;", "u = ({v} + {n}) * 2;", "w = {v} + {n} ;", "z == {v} + {n};"]
    others = ["{v}++;", "{v} = 9;", "{v} += 1;", "q = &{v};", "foo();", "if (a) {{ b = {v} + {n}; }}", "bar({v});"]
    stmts = []
    for _ in range(rng.randint(2, 7)):
        pool = forms if rng.random() < .8 else others
        stmts.append(rng.choice(pool).format(v=v, n=num))
    body = "\n".join("    " + s for s in stmts)
    if rng.random() < .15:
        body = "    if (c) {\n" + body.replace("    ", "        ") + "\n    }\n    " + rng.choice(forms).format(v=v, n=num)
    src = f"void f(int c) {{\n    {decl}\n{body}\n}}\n"
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"shared_sum_local.variants": args}
