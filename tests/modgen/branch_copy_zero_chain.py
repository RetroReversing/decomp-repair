"""Generators for branch_copy_zero_chain: `level = old - 1; value = level; ... if (hit) { hit->r = value; hit->g = 0; } ...`."""


def args(rng):
    ind = "    "
    lines = [f"{ind}s32 level;", f"{ind}s32 value;", f"{ind}s32 old;", f"{ind}struct T *hit;"]
    if rng.random() < .1:
        lines.append(f"{ind}s32 *vp = &value;")
    src_line = rng.choice(["level = old - 1;", "level = old + 2;", "level = foo(old);", "level = old;"])
    lines.append(f"{ind}old = 3;")
    pre = [rng.choice(["x = 1;", "y = old;", "old++;", "z = func();", "level = 0;"]) for _ in range(rng.randint(0, 2))]
    lines += [f"{ind}{p}" for p in pre]
    lines += [f"{ind}{src_line}"] if rng.random() < .85 else []
    if rng.random() < .1:
        lines.append(f"{ind}{rng.choice(['x = 1;', 'y = old;', 'level = 0;'])}")
    lines.append(f"{ind}value = level;" if rng.random() < .9 else f"{ind}level = value;")
    if rng.random() < .1:
        lines.append(f"{ind}{rng.choice(['value = 1;', 'level += 2;', 'old = old + 1;'])}")
    inner = [rng.choice(["hit->r = value;", "hit->r = level;", "hit[1] = value;"]), rng.choice(["hit->g = 0;", "hit->g = 0x0;", "*hit->p = 0;", "hit[2] = 0;", "hit->g = 1;"])]
    if rng.random() < .1:
        inner.append("value = 2;")
    guard = f"{ind}if (hit) {{\n" + "\n".join(f"{ind*2}{i}" for i in inner) + f"\n{ind}}}"
    lines.append(guard)
    lines.append(rng.choice([f"{ind}if (level >= 3) {{ x = 1; }}", f"{ind}if (level >= 3) {{ x = 1; }}", f"{ind}x = old;", f"{ind}x = level;", f"{ind}if (value >= 3) {{ x = 1; }}", f"{ind}level = 4;", ""]))
    body = "\n".join(lines)
    if rng.random() < .1:
        body = f"{ind}while (k) {{\n" + body + f"\n{ind}}}"
    src = "void func_80001(int k) {\n" + body + "\n}\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"branch_copy_zero_chain.variants": args}
