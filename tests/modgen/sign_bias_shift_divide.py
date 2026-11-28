"""Generators for sign_bias_shift_divide: `(s32) (X + ((u32) X >> 31)) >> K` and the narrow `(s16) H` bias statement/inline forms."""
NAME = "func_80001234"
ATOMS = ["D", "arg0->f", "a.b", "arr[3]", "p->q.r", "x", "arr[i + 1]", "g(x)", "x++", "k = 2"]


def _atom(rng):
    return rng.choice(ATOMS[:6] * 3 + ATOMS)


def _wide(rng):
    x = _atom(rng)
    bx = x if rng.random() < .93 else _atom(rng)
    bx = f"({bx})" if rng.random() < .15 else bx
    sign = rng.choice(["31", "0x1F", "0x1f", "31", "30"])
    un = rng.choice(["(u32)", "(unsigned)", "(unsigned int)", "(u32) ", "(s32)"])
    bias = f"({un} {bx} >> {sign})"
    inner = rng.choice([f"{x} + {bias}", f"{bias} + {x}"])
    cast = rng.choice(["(s32) ", "(s32) ", ""])
    k = rng.choice(["1", "2", "0x1", "4", "0x1E", "31", "08", "0", "5"])
    return f"{cast}({inner}) >> {k}"


def _narrow(rng):
    h = _atom(rng)
    c = rng.choice(["s16", "s16", "s8"])
    sh = rng.choice(["0x10", "16"]) if c == "s16" else rng.choice(["0x18", "24"])
    if rng.random() < .1:
        sh = rng.choice(["0x10", "0x18"])
    hx = h if rng.random() < .95 else "other"
    bias = f"(u32) ({hx} << {sh}) >> {rng.choice(['0x1F', '31'])}"
    k = rng.choice(["1", "2", "1", "3"])
    if rng.random() < .5:
        return f"(s32) (({c}) {h} + ({bias})) >> {k}", None
    tv = "t"
    return (f"(s32) (({c}) {h} + {tv if rng.random() < .93 else 'u'}) >> {k}", f"    {tv} = {bias};\n")


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < .55:
            e = _wide(rng)
            ctx = rng.choice(["    f(&G, {e}, 1);", "    x = {e};", "    return {e};", "    y = 2 * {e};", "    y = {e} + 1;", "    y = ({e});",
                              "    z = {e} * 3;", "    z[{e}] = 1;", "    y = a & {e};"])
            lines.append(ctx.format(e=e))
        else:
            e, pre = _narrow(rng)
            if pre:
                lines.append(pre.rstrip("\n"))
                lines.append(rng.choice(["    v = (u16) ({e});", "    v = {e};", "    v = (s16) {e};", "    v = ({e});"]).format(e=e))
            else:
                lines.append(rng.choice(["    v = (u16) ({e});", "    f({e});"]).format(e=e))
    src = f"void {NAME}(void) {{\n" + "\n".join(lines) + "\n}\n"
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"sign_bias_shift_divide.variants": variants}
