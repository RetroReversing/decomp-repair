"""Generators for or_chain_order_repairs: m2c's `|` chains (constant inside or last), the weighted u32 pack, and spoilers."""
NAME = "f"


def pick(rng, good, bad, p=.88):
    return rng.choice(good) if rng.random() < p else rng.choice(bad)


def chain(rng):
    lit = pick(rng, ["0xF6000000", "0xff000000", "0x10", "255", "0xFFU", "3UL"], ["0x1FFFFFFFF", "0x1234567890"], .85)
    ops = rng.sample(["var_v0 * 4", "y", "x", "(a << 8)", "b", "u"], rng.choice([2, 2, 3]))
    if rng.random() > .88:
        ops = rng.choice([ops[:1] + ["g(y)"] + ops[1:], ops + ["lit2 == 3"], ops + ["4"], ops + ["a ? b : x"], ops + ["x++"]])
    items = ops + [lit]
    rng.shuffle(items)
    kind = rng.random()
    if kind < .4:
        e = items[0]
        for i in items[1:]:
            e = f"({e} | {i})"
        return e[1:-1] if rng.random() < .5 else e
    if kind < .7:
        return " | ".join(items)
    if kind < .85:
        return f"({items[0]} | ({' | '.join(items[1:])}))"
    return f"(({items[0]} | {items[1]}) | ({' | '.join(items[2:])}))"


def pack(rng):
    lit = pick(rng, ["0xff000000", "0xF6000000", "0x12345678U"], ["0x1ff000000", "0xff"], .9)
    h, l, v = pick(rng, [("high", "low", "shade")], [("high", "high", "shade"), ("high", "low", "high"), ("a", "b", "c")], .9)
    form = rng.choice([f"(((({lit} | {h}) | {l}) | {v}))", f"((({h} | ((~{l} & {lit}) | {l})) | {v}))", f"((({h} | (~{l} & {lit})) | {l}) | {v})",
                       f"({h} | {l} | {v})", f"({lit} | {h} | {l} | {v})"])
    dest = rng.choice(["out->word", "o.w", "*out", "g_word"])
    after = pick(rng, [""], [f" sink({h});", f" {l} = 1;"], .85)
    typ = pick(rng, ["u32"], ["volatile u32", "s32"], .92)
    return (f"void {NAME}({typ} {v}) {{\n    u32 {h} = {v} << 16; u32 {l} = {v} << 8;\n    do {{ {dest} = {form}; }} while (0);{after}\n}}\n")


def args(rng):
    if rng.random() < .35:
        src = pack(rng)
    else:
        decl = pick(rng, ["u32 a, u32 b, u32 y, u32 x"], ["u32 a, s32 b, u32 y, u32 x", "volatile u32 a, u32 b, u32 y, u32 x", "u32 *a, u32 b, u32 y, u32 x"], .8)
        body = []
        for _ in range(rng.randint(1, 3)):
            body.append(f"    *(u32 *)(p) = (u32) ({chain(rng)});")
        if rng.random() < .3:
            body.append("    { s32 a; }")
        if rng.random() < .1:
            body.append("    goto out;")
        src = f"void {NAME}({decl}) {{\n    u32 var_v0 = 1; u32 u = 2;\n" + "\n".join(body) + "\n}\n"
    a = [src, rng.choice([NAME] * 20 + ["zz"])]
    if rng.random() < .5:
        a.append(rng.choice(["", "typedef volatile unsigned int u32;", "#define low read()", "#define u32 unsigned", "#define a 1", "int __repair_or_part;"]))
    return a


FUNCTIONS = {"or_chain_order_repairs.variants": args}
