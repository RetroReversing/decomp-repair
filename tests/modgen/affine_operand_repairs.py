"""Generators for affine_operand_repairs.variants: functions with s16 tables, `out[i] = tab[1] - tab[2];` stores (narrow loads, pointer
stores, scratch word locals live or dead), `for (i = 0, n = 0; i < 8; i++, n += 4)` counters and `if (c) {x;} else {x;}` guards."""


def operand_part(rng):
    loads = lambda: rng.choice(["tab[1]", "tab[2]", "tab[3]", "*(s16 *)(p + 4)", "*(s16*)p", "(tab[0])", "utab[1]", "wide[1]", "tab[i]"])
    dests = ["out[0]", "out[1]", "out[2]", "*(s16 *)(q + 2)", "*(u16 *)q", "*r", "x", "out[n]", "arr[4]"]
    lines = []
    for _ in range(rng.randint(1, 5)):
        a, b = loads(), loads()
        if rng.random() < .1:
            b = rng.choice(["foo(1)", "k++", "3"])
        lines.append(f"{rng.choice(dests)} = {a} - {b};")
        if rng.random() < .3:
            lines.append(rng.choice(["t0 = 1;", "use(t1);", "t1 = t0;", "if (n) { use(t0); }", "goto L;\nL:"]))
    return lines


def counter_part(rng):
    idx = rng.choice(["i", "i", "j"])
    cnt = rng.choice(["n", "n", "m"])
    bound = rng.choice(["8", "16", "100", "0x10"])
    stride = rng.choice(["4", "8", "2"])
    first = rng.choice([f"t = {cnt};", f"t = {cnt} + 1;", f"out[{idx}] = {cnt};", f"if (t) {{ t = {cnt}; }}", f"t = {cnt};"])
    extra = rng.choice(["", f"out[{idx}] = t;", f"{cnt}++;", f"{idx} = 0;"])
    step = rng.choice([f"{idx}++", f"++{idx}", f"{idx}++"])
    return (f"for ({idx} = 0, {cnt} = 0; {idx} < {bound}; {step}, {cnt} += {stride}) {{\n{first}\n{extra}\n}}")


def guard_part(rng):
    arm = rng.choice(["a();", "x = 1;", "a(); b();", "int z;"])
    arm2 = arm if rng.random() < .8 else "c();"
    return f"if (c) {{ {arm} }} else {{ {arm2} }}"


def src(rng):
    decls = []
    for t, names in (("s32", ["t0", "t1"]), ("int", ["n", "m"]), ("s32", ["t"]), ("unsigned int", ["i"]), ("u32", ["j"])):
        for n in names:
            if rng.random() < .8:
                decls.append(f"{rng.choice([t, t, 'signed int', 's16'])} {n};")
    if rng.random() < .7:
        decls.append(rng.choice(["s32 c = 3;", "int c = 1;", "u32 c = 2;"]))
    params = ["s16 tab[8]", "u16 utab[4]", "s32 wide[4]", "s16 *out", "u8 *p", "u8 *q", "s16 *r", "s16 arr[8]"]
    body = []
    if rng.random() < .8:
        body += operand_part(rng)
    if rng.random() < .6:
        body.append(counter_part(rng))
    if rng.random() < .5:
        body.append(guard_part(rng))
    if rng.random() < .1:
        body.append("volatile int vv;")
    text = f"void f({', '.join(rng.sample(params, rng.randint(2, 8)))}) {{\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n}\n"
    return text


def args(rng):
    return [src(rng), rng.choice(["f"] * 20 + ["nope"])]


FUNCTIONS = {"affine_operand_repairs.variants": args}
