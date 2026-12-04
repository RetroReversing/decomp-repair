"""Generators for float_prefix_stage (tests/module_diff.py): the leading straight-line run of float statements of an m2c-layout
function (loads, sums, reused variables, an accumulator with two adds, `do { } while (0)` scopes, `if/else` with equal arms)."""
VARS = ["t", "u", "a", "b", "c", "acc", "s", "r", "w", "e"]


def load(rng, p):
    off = rng.choice(["0x54", "0x58", "0x70", "0x5C", "4", "8", "0x60"])
    if rng.random() < .75:
        return f"M2C_FIELD({p}, f32 *, {off})"
    return f"*((f32 *)(((char *){p}) + {off}))"


def atom(rng, p, vs):
    return rng.choice(vs) if rng.random() < .55 else load(rng, p)


def run(rng, p, vs):
    out = []
    acc, t, u = rng.sample(vs, 3)
    parts = []
    if rng.random() < .8:   # accumulator staging
        parts.append([f"{acc} = {load(rng, p)};", f"{acc} += {atom(rng, p, [t, u])};", f"{acc} += {atom(rng, p, [t, u])};"])
    if rng.random() < .7:   # reused variable
        parts.append([f"{t} = {load(rng, p)};", f"{t} = {load(rng, p)} + {t};"])
    for _ in range(rng.randint(0, 3)):   # loaded temporary folded into a sum
        x, y = rng.sample(vs, 2)
        parts.append([f"{x} = {load(rng, p)};", f"{y} = {rng.choice(vs)} + {x};"])
        if rng.random() < .4:
            parts[-1].append(f"{y} += {x};")
    if rng.random() < .5:
        x, y = rng.sample(vs, 2)
        parts.append([f"{x} = {y} + {load(rng, p)};", f"{x} -= {load(rng, p)};"])
    rng.shuffle(parts) if rng.random() < .3 else None
    for part in parts:
        out.extend(part)
    for _ in range(rng.randint(0, 5)):
        x = rng.choice(vs)
        out.append(rng.choice([f"{x} += 8.0f;", f"{x} = {rng.choice(vs)} + {rng.choice(vs)};", f"{x} = {load(rng, p)};", f"{x} -= {atom(rng, p, vs)};"]))
    return out


def wrap(rng, stmts, indent):
    rows = []
    for s in stmts:
        k = rng.random()
        if k < .08:
            rows += [f"{indent}do", f"{indent}{{", f"{indent}    {s}", f"{indent}}} while (0);"]
        elif k < .12:
            rows += [f"{indent}{{", f"{indent}    {s}", f"{indent}}}"]
        elif k < .16:
            rows += [f"{indent}if (flag)", f"{indent}{{", f"{indent}    {s}", f"{indent}}}", f"{indent}else", f"{indent}{{", f"{indent}    {s}", f"{indent}}}"]
        elif k < .18:
            rows.append(f"{indent}foo({s[:-1]});")
        else:
            rows.append(f"{indent}{s}")
    return rows


def args(rng):
    vs = rng.sample(VARS, rng.randint(4, 7))
    p = rng.choice(["p", "arg0", "box"])
    ty = rng.choice(["f32"] * 6 + ["float", "s32"])
    stmts = run(rng, p, vs)
    indent = rng.choice(["    ", "    ", "\t"])
    decls = [f"{indent}{ty} {', '.join(vs)};"] if rng.random() < .85 else [f"{indent}{ty} {v};" for v in vs]
    tail = rng.choice([[f"{indent}return {rng.choice(vs)};"], [f"{indent}*out = {rng.choice(vs)};", f"{indent}return;"], [], [f"{indent}{rng.choice(vs)} = 0.0f;"]])
    body = decls + wrap(rng, stmts, indent) + tail
    if rng.random() < .05:
        body.insert(rng.randint(0, len(body)), "#define X 1")
    if rng.random() < .05:
        body.insert(len(decls), f"{indent}goto end;")
    ret = rng.choice(["f32", "void"])
    src = f"{ret} func({'void *' + p}, f32 *out, s32 flag) {{\n" + "\n".join(body) + "\n}\n"
    return [src, rng.choice(["func"] * 19 + ["other"])]


FUNCTIONS = {"float_prefix_stage.variants": args}
