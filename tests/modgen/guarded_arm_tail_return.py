"""Generators for guarded_arm_tail_return (tests/module_diff.py): `if (C) { S } T return;` shapes."""

CONDS = ["phase != 0", "phase == 1", "x", "a < b", "!ready", "p->flag & 2", "f(x) != 0", "a == b && c", "n > 0"]
ARMS = ["state = 1;", "self->mode = 3; x = 2;", "t = 0; u = 1; v = 2;", "state = 1;", "play(1);", "x = 2;", "y = a + b;", "int z = 1;", "a = b; return;", "i++; j--; k = 1; l = 2; m = 3;"]
TAILS = ["play(0x96);", "timer = 0;", "self->mode = 3;", "foo(a, b);", "q = 1;", "play(0x96);", "timer = 0;", "label:", "if (z) w = 1;", "int k = 3;", "x = f(1);"]


def args(rng):
    parts = []
    for _ in range(rng.randint(1, 2)):
        ind = rng.choice(["    ", "    ", "  ", "\t", ""])
        arm = "\n".join(f"{ind}    {rng.choice(ARMS)}" for _ in range(rng.randint(1, 2)))
        tail = "\n".join(f"{ind}{rng.choice(TAILS)}" for _ in range(rng.randint(1, 3)))
        ret = rng.choice(["return;", "return 0;", "return x;", "return;", "x = 1;"])
        els = rng.choice(["", "", "", "", "", f"{ind}else {{ y = 2; }}\n"])
        pre = rng.choice(["", "else ", "x = 1; "]) if rng.random() < .2 else ""
        parts.append(f"{ind}{pre}if ({rng.choice(CONDS)}) {{\n{arm}\n{ind}}}\n{els}{tail}\n{ind}{ret}")
    src = "void f(int phase) {\n" + "\n".join(parts) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz", ""]


FUNCTIONS = {"guarded_arm_tail_return.variants": args}
