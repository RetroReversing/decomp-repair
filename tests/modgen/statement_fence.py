"""Generators for statement_fence (tests/module_diff.py): constant runs, arithmetic statements read later, stores before calls."""
from .wave3_m_common import func

LV = ["mask", "cm", "o->scale", "p->a", "x", "arr[2]", "g_val", "s.f"]


def constant(rng):
    return f"{rng.choice(LV)} = {rng.choice(['0', '1', '-2', '0x10', '2.0f', '3u'])};"


def arith(rng):
    local = rng.choice(["t", "u", "v"])
    return f"{local} = {rng.choice(['D_80001234', 'o->x', '*(s32*)p', 'M2C_FIELD(o, s32, 4)', 'a', 'b'])} {rng.choice(['*', '+', '-', '<<'])} 2;", local


def store(rng):
    return f"{rng.choice(['o->scale', 'p->v[1]', '*(s32 *)q', 'M2C_FIELD(o, s32, 8)'])} = {rng.choice(['value', 'a', 'v'])};"


def gen(rng):
    lines = []
    reads = []
    for _ in range(rng.randint(2, 7)):
        k = rng.random()
        if k < .3:
            for _ in range(rng.randint(1, 4)):
                lines.append(constant(rng))
        elif k < .5:
            line, local = arith(rng)
            lines.append(line)
            reads += [f"r = {local} + 1;", f"f({local}, {local});"]
            lines += rng.sample(reads, min(len(reads), rng.randint(0, 3)))
        elif k < .7:
            lines.append(store(rng))
            lines.append(rng.choice(["next = lookup(o);", "f(o);", "x = 1;", "if (a) { g(); }"]))
        elif k < .8:
            lines.append("do { " + constant(rng) + " } while (0);")
        elif k < .9:
            lines.append(rng.choice(["if (a) {\n        " + constant(rng) + "\n        " + constant(rng) + "\n    }", "{ " + constant(rng) + " }", "while (c) { f(); }"]))
        else:
            lines.append(rng.choice(["x = y;", "return;", "label:", "g();"]))
    if rng.random() < .05:
        lines.append(rng.choice(["asm(\"nop\");", "goto end;", "volatile int z;"]))
    body = "\n".join("    " + l for l in lines)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"statement_fence.variants": gen}
