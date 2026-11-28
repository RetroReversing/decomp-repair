"""Generators for product_operand_reuse_repairs (tests/module_diff.py): `g = A * B;` with a scalar local assigned later."""


def args(rng):
    factors = ["((a * 0xC00) / 60) * rate >> 3", "lhu", "x + 1", "p->r", "(a + b)", "foo(1)", "v", "(a * 2)", "a ? b : c", "y << 2"]
    compound = ["((a * 0xC00) / 60) * rate >> 3", "x + 1", "(a + b)", "foo(1)", "(a * 2)", "a ? b : c", "y << 2", "((a * 0xC00) / 60)"]
    plain = ["lhu", "p->r", "v", "arr[2]", "3"]
    left, right = (rng.choice(factors), rng.choice(factors)) if rng.random() < .25 else (rng.choice(compound), rng.choice(plain))
    if rng.random() < .5:
        left, right = right, left
    mult = rng.choice(["{} * {}", "{} * {}", "({}) * {}", "{} * ({})", "{} * {} * 2"]).format(left, right)
    h = rng.choice(["h", "t"])
    decl = [f"    {rng.choice(['s32', 'int', 'u16', 'register short', 'float'])} {v};" for v in (h, "g", "k") if rng.random() < .9]
    lines = [f"    g = {mult};"]
    tail = [f"    {h} = {rng.choice(['a + b', 'k', h + ' + 1', 'foo(2)', '0'])};", f"    k = {h} * 2;"]
    if rng.random() < .1:
        lines.insert(0, f"    {h} = 1;")
    body = decl + lines + (tail if rng.random() < .85 else [])
    if rng.random() < .25:
        body = body[:-1] + ["    if (k) {", *tail, "    }"]
    if rng.random() < .2:
        body.append(f"    k = {h} == 1;")
    src = "void f(void) {\n" + "\n".join(body) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"product_operand_reuse_repairs.variants": args}
