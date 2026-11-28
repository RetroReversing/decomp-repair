"""Generators for argument_comma_store: a constant store before a call whose arguments are constants, locals or other fields."""


def args(rng):
    ind = "    "
    kind = rng.random()
    if kind < .5:
        store = rng.choice(["p->state = 5;", "p->state = 0x10;", "p->state = -1;", "p->state = g();", "q->state = 5;", "p->state += 5;", "p->x = 1.5f;"])
        arg = lambda: rng.choice(["p->x", "p->y", "p->state", "q->y", "other", "angle", "3", "-2", "(s16) p->x", "(u8)(p->y)", "f(1)", "1.0f", "p->x + 1"])
        decl = "Obj *p, Obj *q"
    else:
        store = rng.choice(["M2C_FIELD(a, s32 *, 0x10) = 0;", "M2C_FIELD(a, s16 *, 0x12) = 7;", "M2C_FIELD(a, u8 *, 0x1) = 1;",
                            "M2C_FIELD(a, s32 *, 010) = 1;", "M2C_FIELD(a, foo *, 4) = 1;", "M2C_FIELD(a, f32 *, 0x20UL) = 0;"])
        arg = lambda: rng.choice(["M2C_FIELD(a, s16 *, 0x12)", "M2C_FIELD(a, s32 *, 0x14)", "M2C_FIELD(a, s32 *, 0x10)", "M2C_FIELD(b, s32 *, 0x10)",
                                  "M2C_FIELD(a, u8 *, 0x0)", "x", "7", "0x7fUL", "a"])
        decl = "void *a, void *b"
    callee = rng.choice(["turn", "g", "if", "while", "turn"])
    n = rng.randint(0, 3)
    call = f"{callee}({', '.join(arg() for _ in range(n))})"
    if rng.random() < .5 and callee not in ("if", "while"):
        call = f"angle = {call}"
    mid = rng.choice(["", "", ind + "x = 2;\n"])
    src = (f"typedef struct {{ short x; short y; char pad[8]; char state; }} Obj;\nshort turn(int, int);\nvoid f({decl}, int other) {{\n{ind}short angle;\n"
           f"{ind}int x;\n{ind}{store}\n{mid}{ind}{call};\n{ind}p = 0;\n}}\n")
    if rng.random() < .1:
        src = src.replace("void f(", "volatile int f(")
    return [src, rng.choice(["f"] * 19 + ["z"])]


FUNCTIONS = {"argument_comma_store.variants": args}
