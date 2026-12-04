"""Generators for nested_assign_call_arms (tests/module_diff.py): a tree of ifs that set one argument, then the call that reads it."""


def tree(rng, var, depth):
    lit = lambda: rng.choice(["0x17", "0x1A", "0x1B", "3", "0", "0XFF"])
    cond = lambda: rng.choice(["a < b", "c < a", "!(c < a)", "!(a) && b", "x == 1", "!(f(a) < b)", "! (a < (b))"])
    def block():
        parts = []
        if rng.random() < .93:
            parts.append(f"{var} = {lit()};")
        if depth > 0 and rng.random() < .5:
            parts.append(tree(rng, var, depth - 1))
        if rng.random() < .03:
            parts.append(f"{var} += 1;")
        return " ".join(parts)
    out = f"if ({cond()}) {{ {block()} }}"
    r = rng.random()
    if r < .7:
        out += f" else {{ {block()} }}"
    elif r < .7 and depth > 0:
        out += f" else {tree(rng, var, depth - 1)}"
    return out


def args(rng):
    var = rng.choice(["v", "v", "mode"])
    call = rng.choice([f"f(p, {var}, 0x1B);", f"g({var});", f"h(p, {var}, {var});", "k(p, q);", f"f(p, {var}, x.{var});", f"f(p, {var}(1));"])
    pre = rng.choice(["", f"    s32 {var};\n", f"    s32 {var};\n", "    z();\n"] + [f"    {var} = 0;\n"] * 0)
    post = rng.choice(["", "", "", "", f"    use({var});\n", "    done();\n"])
    t = tree(rng, var, rng.randint(0, 2))
    if rng.random() < .5:
        t = t.replace(" { ", " {\n        ").replace(" }", "\n    }")
    inner = f"{pre}    {t}\n    {call}\n{post}"
    if rng.random() < .2:
        inner = f"    if (w) {{\n    {inner.replace(chr(10), chr(10) + '    ')}}}\n"
    src = f"void func(s32 p)\n{{\n{inner}}}\n"
    if rng.random() < .04:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["func"] * 19 + ["other"])]


FUNCTIONS = {"nested_assign_call_arms.variants": args}
