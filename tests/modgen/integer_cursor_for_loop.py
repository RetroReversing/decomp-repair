"""Generators for integer_cursor_for_loop (tests/module_diff.py): m2c's guarded copy loop (bound local, integer cursors) with its
variations: the cursors' starts (stable and not), a second read of the bound, other bounds, volatile and extra cursors."""
STARTS = ["base & 0xB07FFFFF", "base", "mask", "get(base)", "*(s32 *)base", "D_value", "base + 8", "(s32) mask", "0", "moved", "base++"]
BOUNDS = ["size >> 2", "get(0x14)", "size", "size >> 2", "mask & 0xFF", "D_value", "size + 1"]


def source(rng, name):
    good = ["base & 0xB07FFFFF", "base", "mask", "base + 8", "(s32) mask"]
    a, b = (rng.choice(good) if rng.random() < .85 else rng.choice(STARTS) for _ in range(2))
    bound = "size >> 2" if rng.random() < .6 else rng.choice(BOUNDS)
    kind = rng.choice(["u32", "u32", "s32", "int"])
    extra = rng.random() < .35
    decls = [f"    s32 base;", f"    u32 size;", f"    {kind} n;", "    u32 i;", "    s32 src;", "    s32 dst;"]
    if extra:
        decls.append("    s32 one;")
    if rng.random() < .1:
        decls.append("    s32 moved;")
    if rng.random() < .03:
        decls.append("    volatile s32 vv;")
    pre = ["    base = get(0x10) & mask;", "    size = get(0x14);", f"    n = {bound};", "    i = 0;" if rng.random() < .95 else "    i = 1;"]
    if rng.random() < .05:
        pre.insert(rng.randint(0, 3), "    count++;")
    inner = ["        n = n;" if rng.random() < .9 else "", f"        dst = {a};", f"        src = {b};"]
    if extra:
        inner.append(f"        one = {rng.choice(good) if rng.random() < .8 else rng.choice(STARTS)};")
    body = ["            put((s32 *)dst, get(src));"]
    if extra:
        body.append("            use(one);")
    if rng.random() < .1:
        body.append("            moved++;")
    steps = ["            dst += 4;", "            i += 1;" if rng.random() < .93 else "            i++;", "            src += 4;"]
    if extra:
        steps.append("            one++;" if rng.random() < .7 else "            one += 3;")
    if rng.random() < .15:
        rng.shuffle(steps)
    cond = rng.choice(["i < n"] * 8 + ["i < 10", "*dst >= 0"])
    after = rng.choice(["    done();"] * 6 + ["    done(n);", "    moved = 1;\n    done();", "    done(i);"])
    guard = rng.choice(["if (n != 0) {"] * 9 + ["if (n) {", "if (n != 0)"])
    return (f"void {name}(u32 mask) {{\n" + "\n".join(decls) + "\n\n" + "\n".join(pre) + f"\n    {guard}\n"
            + "\n".join(l for l in inner if l) + "\n        do {\n" + "\n".join(body + steps) + f"\n        }} while ({cond});\n    }}\n{after}\n}}\n")


def args(rng):
    name = rng.choice(["copy", "copy", "f"])
    return [source(rng, name), name if rng.random() < .95 else "nope"]


FUNCTIONS = {"integer_cursor_for_loop.variants": args}
