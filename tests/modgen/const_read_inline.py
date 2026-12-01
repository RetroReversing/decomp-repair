"""Generators for const_read_inline: plane/vector routines with copy locals read through pointer parameters (docstring of the module)."""

FIELDS = ["x", "y", "z"]


def args(rng):
    name = rng.choice(["f", "func_80001000", "plane"])
    ptrs = ["p1", "p2", "p3"][:rng.randint(1, 3)]
    out = rng.choice(["Pl *out", "Pl *out", "f32 *out", "Pl *out"])
    ptypes = rng.choice([[f"V3 *{p}" for p in ptrs], [f"const V3 *{p}" for p in ptrs], [f"{rng.choice(['V3 *', 'V3*', 'V3 * '])}{p}" for p in ptrs]])
    sig = ", ".join([out] + ptypes + rng.choice([[], [], ["s32 n"], ["int *cnt"]]))
    lines = []
    locs = []
    for k in range(rng.randint(1, 5)):
        t = rng.choice(["f32", "f32", "f32", "s32", "unsigned int"])
        n = rng.choice([f"d{k}", f"d{k}", f"dy{k}"])
        a, b = rng.choice(ptrs), rng.choice(ptrs)
        f = rng.choice(FIELDS)
        kinds = [f"{a}->{f} - {b}->{rng.choice(FIELDS)}", f"{a}->{f}", f"{a}[1].{f} + 1.0f", f"{a}->{f} * 2", f"foo({a}->{f})", f"{a}->{f}++",
                 "1 + 2", f"{a}->{f} && {b}->{f}", f"&{a}->{f}"]
        if locs and rng.random() < .4:
            kinds.append(f"{rng.choice(locs)} * {a}->{f}")
            kinds.append(f"{rng.choice(locs)} - {rng.choice(locs)}")
        e = rng.choice(kinds[:4] * 3 + kinds[4:] + (kinds[-2:] if locs else []))
        lines.append(f"    {t} {n} = {e};")
        locs.append(n)
        if rng.random() < .08:
            lines.append(f"    {n} = 0;")
    for _ in range(rng.randint(1, 4)):
        parts = [rng.choice(locs) for _ in range(rng.randint(1, 3))]
        lines.append(rng.choice([f"    out->a = {' * '.join(parts)};", f"    out->b = {parts[0]} + {parts[-1]};", f"    *out = {parts[0]};", f"    g({parts[0]}, {rng.choice(ptrs)});",
                                 f"    {rng.choice(ptrs)}->x = {parts[0]};" if rng.random() < .1 else f"    out->c = {' - '.join(parts)};"]))
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), "    if (n) {")
        lines.append("    }")
    if rng.random() < .1:
        lines.insert(1, "    return;")
    src = f"s32 {name}({sig}) {{\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n    /* c */\n", 1)
    return [src, name if rng.random() < .96 else "zz", rng.choice(["", "", "nop"])]


FUNCTIONS = {"const_read_inline.variants": args}
