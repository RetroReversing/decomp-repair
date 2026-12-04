"""Generators for result_constant_returns (tests/module_diff.py): an if/else tree around a result local and `return V;`."""

LITS = ["0", "1", "2", "0x10", "3u", "7L", "0xFFu", "-1", "g()", "a", "00"]


def stmt(rng, v, depth):
    k = rng.random()
    if k < .3:
        return f"{v} = {rng.choice(LITS)};"
    if k < .4:
        return rng.choice(["k();", "t = g();", f"{v} += 1;", f"{v}++;", f"{v} |= 2;", "return h();", "return 5;", f"return {v};", f"return {v} ;"])
    if depth < 3 and k < .85:
        return iff(rng, v, depth + 1)
    if depth < 3 and k < .9:
        return "{ " + " ".join(stmt(rng, v, depth + 1) for _ in range(rng.randint(1, 3))) + " }"
    return rng.choice(["k();", f"{v} = {rng.choice(LITS[:6])};"])


def block(rng, v, depth):
    return "{\n" + "\n".join(stmt(rng, v, depth) for _ in range(rng.randint(1, 4))) + "\n}"


def iff(rng, v, depth):
    cond = rng.choice(["a != 0", "b == 2", "t & 0x9000", "a"])
    s = f"if ({cond}) {block(rng, v, depth)}"
    r = rng.random()
    if r < .3:
        s += f" else {block(rng, v, depth)}"
    elif r < .4:
        s += f" else {iff(rng, v, depth + 1)}"
    elif r < .45:
        s += f" else {stmt(rng, v, depth)}"
    return s


def args(rng):
    v = rng.choice(["var_v0", "r", "res"])
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    body = [f"{v} = {rng.choice(LITS[:6])};"] if rng.random() < .9 else []
    for _ in range(rng.randint(1, 3)):
        body.append(iff(rng, v, 0))
    body.append(rng.choice([f"return {v};"] * 6 + ["return 0;", f"g(&{v});"]))
    if rng.random() < .05:
        body.insert(1, rng.choice(["while (a) { a--; }", "switch (a) { }", "lab:", "goto lab;"]))
    src = f"s32 {name}(s32 a, s32 b) {{\n    s32 {v};\n    s32 t;\n" + "\n".join(body) + "\n}\n"
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"result_constant_returns.variants": args}
