"""Generators for store_expression_forms (tests/module_diff.py): a run of float temporaries feeding indexed stores."""
from . import common
from .wave3_m_common import func


def variants(rng):
    names = ["sx", "cx", "sy", "cy", "sz", "cz"]
    temps = rng.sample(["czsy", "t0", "m01", "m02", "q", "r"], 4)
    kind = rng.choice(["f32", "f32", "f32", "float", "s32", "f64"])
    decl = [f"    {kind} {n};" for n in names + temps[:rng.randint(2, 4)]]
    if rng.random() < .1:
        decl.pop()
    body = list(decl)
    run = []
    run.append(f"    {temps[0]} = cz * sy;")
    run.append(f"    {temps[1]} = {rng.choice(['sx * cx', '-sz', 'cy + 1.0f', 'g(sx)', 'p->x * 2'])};")
    run.append(f"    {temps[2]} = {temps[0]} * sx;")
    if rng.random() < .8:
        run.append(f"    {temps[2]} {rng.choice(['-', '+', '*', '/'])}= {rng.choice(['sz * cx', temps[1], '(cx + 1)', 'cx - cy'])};")
    if rng.random() < .25:
        run.append(f"    {names[2]} = -{names[2]};")
    base = rng.choice(["matrix", "m"])
    idxs = [rng.choice(["0", "1", "2", "0x3", "4", "07"] if rng.random() < .05 else ["0", "1", "2", "0x3", "4", "5"]) for _ in range(rng.randint(2, 4))]
    if rng.random() < .8:
        idxs = rng.sample(["0", "1", "2", "3", "4", "5", "6"], len(idxs))
    for i in idxs:
        v = rng.choice([temps[2], temps[0], temps[1], f"{temps[0]} + {temps[2]}", f"({temps[2]})", "cx * sz", f"{base}[0] + 1"])
        run.append(f"    {base}[{i}] = {v};")
    rng.shuffle(run) if rng.random() < .1 else None
    body += run
    if rng.random() < .3:
        body.insert(len(decl) + rng.randint(0, 2), "    if (c) { x = 1; }")
    if rng.random() < .3:
        body.append(f"    r = {rng.choice(temps)};")
    if rng.random() < .1:
        body.append("    goto out;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"store_expression_forms.variants": variants}
