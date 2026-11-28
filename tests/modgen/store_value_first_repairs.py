"""Generators for store_value_first_repairs: float-to-int stores through pointers/arrays, some with calls, side effects or `#`."""

CASTS = ["s16", "u8", "s32", "f32", "int", "unsigned short", "u16", "float", "s8"]
LHS = ["rs->vp[i].h[4]", "p->x", "arr[i]", "g->v[2]", "s.a", "x", "q->w[idx + 1]", "*p", "D_800[3]"]
RHS = ["f * 4.0f", "a * 2.5", "(f32)n / 3.0f", "x + 1", "foo(f) * 2.0f", "f++ * 1.5f", "v = 3.0f", "f32_val * 8.f", "g->sc * 4f", "(s32)(a * 0.5f)"]


def statement(rng):
    lhs, ty, rhs = rng.choice(LHS), rng.choice(CASTS), rng.choice(RHS)
    ind = rng.choice(["  ", "    ", "", "\t"])
    kind = rng.random()
    if kind < .75:
        return f"{ind}{lhs} = ({ty})({rhs});" if rng.random() < .5 else f"{ind}{lhs} = ({ty}) {rhs};"
    if kind < .85:
        return f"{ind}n = n + 1;"
    if kind < .9:
        return f"{ind}if (a) {{ b = 1; }}"
    return f"{ind}{lhs} == ({ty}){rhs};"


def args(rng):
    body = "\n".join(statement(rng) for _ in range(rng.randint(1, 8)))
    if rng.random() < .05:
        body += "\n#define X 1"
    if rng.random() < .05:
        body = "  s16 tv1;\n" + body
    src = rng.choice(["", "extern int g;\n"]) + "void f(void) {\n  int n;\n" + body + "\n}\n"
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"store_value_first_repairs.variants": args}
