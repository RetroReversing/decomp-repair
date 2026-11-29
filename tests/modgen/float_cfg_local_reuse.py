"""Generators for float_cfg_local_reuse: MIPS functions with several f32 locals used in sequence, branches and loops."""

CALLS = ["osSetTime", "func_80001000", "set_scale", "gfx_cmd"]


def stmt(rng, names, depth):
    v = lambda: rng.choice(names)
    r = rng.random()
    if depth > 2:
        r *= .5
    if r < .25:
        return f"{v()} = {rng.choice(['1.0f', 'get(1)', 'g_x', 'arg0 * 2'])};"
    if r < .5:
        return f"{rng.choice(CALLS)}({v()}, {rng.choice(['0', 'b', v()])});"
    if r < .58:
        return f"{v()} = {v()} + {v()};"
    if r < .64:
        return f"s_val = {v()};"
    if r < .7:
        return "return;"
    if r < .74:
        return f"goto L0;"
    body = lambda: "{\n" + "".join("        " + stmt(rng, names, depth + 1) + "\n" for _ in range(rng.randint(1, 3))) + "    }"
    if r < .84:
        return f"if (a) {body()}" + (f" else {body()}" if rng.random() < .4 else "")
    if r < .92:
        return f"while (b) {body()}"
    return f"for (i = 0; i < a; i++) {body()}"


def segment(rng, n):
    """One local's life: define it, use it (maybe through a branch or loop), done."""
    inner = rng.choice([f"{rng.choice(CALLS)}({n}, b);", f"s_val = {n};", f"{n} = {n} + 1.0f;"])
    r = rng.random()
    use = inner if r < .6 else f"if (a) {{\n        {inner}\n    }}" if r < .8 else f"while (b) {{\n        {inner}\n    }}"
    return [f"{n} = {rng.choice(['1.0f', 'get(1)', 'g_x', 'arg0 * 2'])};", use]


def function(rng):
    names = rng.sample(["f_a", "f_b", "f_c", "f_d", "sp10", "sp14", "temp_f0", "x_1"], rng.randint(2, 5))
    decl = "".join(f"    f32 {n};\n" for n in names)
    if rng.random() < .3:
        decl += "    s32 i;\n"
    lines = []
    pending = []
    for n in names:
        seg = segment(rng, n)
        if rng.random() < .35 and pending:  # interleave with the previous local: they conflict
            lines.insert(rng.randint(0, len(lines)), seg[0])
            lines.append(seg[1])
        else:
            lines.extend(seg)
        pending.append(n)
    if rng.random() < .4:
        lines.insert(rng.randint(0, len(lines)), stmt(rng, names, 0))
    body = "".join("    " + l + "\n" for l in lines)
    if rng.random() < .2:
        body += "L0:\n    use(a);\n"
    src = f"void func(s32 a, s32 b) {{\n{decl}{body}}}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("f32 ", "volatile f32 ", 1)
    elif r < .06:
        src = src.replace("    f32", "    {\n    f32", 1)
    elif r < .09:
        src = src.replace(f"f32 {names[0]};", f"f32 {names[0]}, q;", 1)
    elif r < .11:
        src = src.replace("(", "(&", 1)
    elif r < .13:
        src = src.replace("    f32", "    asm(\"nop\");\n    f32", 1)
    elif r < .15:
        src = "#define f_a f_b\n" + src
    elif r < .17:
        src = src.replace("s_val = ", "s.f_a = ", 1)
    return src


def args_(rng):
    return [function(rng), rng.choice(["func"] * 20 + ["nope"]),
            rng.choice(["", "", "", "typedef volatile float f32;\n", "#define f32 float\n"])]


FUNCTIONS = {"float_cfg_local_reuse.variants": args_}
