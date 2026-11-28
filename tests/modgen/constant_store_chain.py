"""Generators for constant_store_chain (tests/module_diff.py): bodies with runs of adjacent stores of one literal among other statements."""
NAME = "run"

LHS = ["*(u16 *) (p + {k})", "p->f{k}", "p[{k}]", "D_8000{k}", "*(s32 *)(q + {k})", "g.a{k}", "foo(p)->x{k}", "(*q).m{k}"]
OTHER = ["i = 0x40;", "p->x = 0;", "if (p[0] == 0x40) { p[1] = 2; p[2] = 3; }", "s32 j;", "return 5;", "x += 3;", "a == 1;", "u8 *r = p;",
         "else y = 2;", "foo(a, b);", "q->w = a ? 1 : 2;"]
VALUES = ["0x40", "0", "-1", "3", "1.5f", "7u", "0xFFL"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        if rng.random() < .55:
            value = rng.choice(VALUES)
            for k in range(rng.randint(1, 10)):
                lhs = rng.choice(LHS).format(k=k * 2)
                if rng.random() < .8:
                    lhs = LHS[(k + len(lines)) % 3].format(k=k * 2)
                v = value if rng.random() < .93 else rng.choice(VALUES)
                lines.append(f"{lhs} = {v};")
        else:
            lines.append(rng.choice(OTHER))
    sep = rng.choice(["\n  ", " ", "\n"])
    pre = rng.choice(["", "", "#define X 1\n", "/* c */ "])
    src = f"{pre}void {NAME}(u8 *p)\n{{\n  {sep.join(lines)}\n}}\n"
    if rng.random() < .1:
        src = src.replace("p->", "p.")
    return [src, NAME]


FUNCTIONS = {"constant_store_chain.variants": variants}
