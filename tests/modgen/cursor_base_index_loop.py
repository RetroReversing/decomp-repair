"""Generators for cursor_base_index_loop (tests/module_diff.py): `q = p + 2; i = 0; [if (E)] do { q[k] reads; ++i; q += S; } while (i < E);`
with the shapes the repair refuses (jumps, wrong steps, cursor reuse, impure bounds, octal step literals)."""
NAME = "func_80001234"


def variants(rng):
    q = rng.choice(["q", "cur", "p2"])
    i = rng.choice(["i", "n", "idx"])
    size = rng.choice(["3"] * 6 + ["4", "0x10", "1", "2", "0", "00", "010"] if rng.random() < .15 else ["3", "4", "0x10", "1", "2", "12"])
    bound = rng.choice(["p[1]"] * 4 + ["count", "count", "p[1] ", "n2", "f(p)", "*pp", "arr[i]"])
    reads = []
    for k in range(rng.randint(1, 4)):
        form = rng.choice(["{q}[{k}]"] * 6 + ["(({q}))[{k}]", "({q})[{k}]", "{q} [ {k} ]", "{q}", "{q}[{q}[0]]", "*{q}"]) if rng.random() < .3 else "{q}[{k}]"
        reads.append(f"        x{k} = {form.format(q=q, k=k)};\n")
    inc = rng.choice([f"++{i};", f"{i}++;", f"{i} += 1;", f"{i} += 2;", f"{i} = 0;"] * 1 + [f"++{i};"] * 4)
    step_pos = rng.random()
    step = f"        {q} += {size};\n"
    extra = rng.choice([""] * 12 + ["        if (x0) continue;\n", "        if (x0) break;\n", "        if (x0) { y = 1; }\n", "        z = " + q + "[0];\n"])
    body = "".join(reads) + extra + (f"        {inc}\n" + step if step_pos < .85 else step + f"        {inc}\n")
    cond = rng.choice([f"{i} < {bound.strip()}"] * 5 + [ f"{i} != {bound.strip()}", f"{bound.strip()} > {i}", f"{i} <  {bound}"])
    guard = rng.choice([f"if ({bound.strip()}) ", f"if ({bound.strip()} > 0) ", f"if ({bound.strip()} != 0) ", "if (flag) ", f"if ({bound.strip()}) {{\n    ", ""])
    close = "\n    }" if guard.endswith("{\n    ") else ""
    setup = f"    {q} = p + 2;\n" if rng.random() < .93 else ""
    zero = f"    {i} = 0;\n" if rng.random() < .93 else ""
    swap = rng.random() < .1
    head = zero + setup if swap else setup + zero
    mid = rng.choice(["", "", f"    {i} = 0;\n", f"    g({i});\n"]) if rng.random() < .15 else ""
    after = rng.choice(["", "", f"    {q} = 0;\n", f"    g({q});\n"])
    src = f"void {NAME}(s32 *p, s32 count) {{\n    s32 x0, x1, x2, x3, y, z, flag;\n    s32 *{q};\n    s32 {i};\n{head}{mid}    {guard}do {{\n{body}    }} while ({cond});{close}\n{after}}}\n"
    if rng.random() < .3:  # a second loop
        src = src.replace("}\n", "    " + head.strip() + "\n    do {\n" + body + "    } while (" + cond + ");\n}\n", 1) if False else src
    return [src, NAME if rng.random() < .97 else "zz", ""]


FUNCTIONS = {"cursor_base_index_loop.variants": variants}
