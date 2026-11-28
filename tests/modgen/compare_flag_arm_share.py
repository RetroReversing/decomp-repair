"""Generators for compare_flag_arm_share: `if (c) { ... if (a < b) ...} else { x = y * 100; }` shapes."""


def args(rng):
    ind = "    "
    cond = rng.choice(["D[ch] < o->vol", "a > b", "a <= b", "x >= y", "D[ch] < o->vol", "a < b", "a < b", "a > b", "a == b", "f(a) < b", "a < b && c", "a < 1.0f", "a << 2"])
    inner = rng.choice([f"if ({cond}) {{ o->vol = D[ch]; }}"] * 4 + [f"if ({cond})\n{ind*2}o->vol = 1;", "x = 1;"])
    store = rng.choice(["o->x64 = o->x70 * 100;", "o->x64 = o->x70 * 100;", "v = a + b;", "o->x64 = o->y;", "v = a + b;", "v = f(a) * 2;", "flag = a * 2;", "v = a ? 1 : 2;", "x = -a;", "v = a * 2.0f;"])
    els = rng.choice(["else", "else", "else if (z)", "else if (z > 1)", "elsewhere", ""])
    then = f"{{\n{ind*2}o->vol = q;\n{ind*2}{inner}\n{ind}}}"
    tail = f" {els} {{\n{ind*2}{store}\n{ind}}}" if els else ""
    body = f"{ind}if (k) {then}{tail}\n"
    if rng.random() < .2:
        body += f"{ind}if (m) {{ {inner} }} else {{ {store} }}\n"
    name = rng.choice(["func_80001"] * 9 + ["other"])
    src = f"void func_80001(int k) {{\n{body}}}\n"
    if rng.random() < .1:
        src = src.replace("{\n", "{ ", 1)
    if rng.random() < .1:
        src = src.replace("k", "flag", 1)
    return [src, name]


FUNCTIONS = {"compare_flag_arm_share.variants": args}
