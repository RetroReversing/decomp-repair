"""Generators for constant_term_regroup (tests/module_diff.py): `(a + K) - b` shapes in expressions."""


def operand(rng):
    return rng.choice(["a", "h", "p->x", "arr[i]", "foo(a, b)", "(a * 2)", "f32 x", "1.5", "3", "s.t.u", "g(x)[2]"])


def other(rng):
    return rng.choice(["b", "(random() >> 5)", "q->n", "foo(3)", "arr[j]", "7", "(c + d)", "(s16) b", "((u8 *) p)->x"])


def args(rng):
    ind = "    "
    lines = []
    for _ in range(rng.randint(1, 4)):
        k = rng.choice(["0x200", "4", "0x10", "010", "1.0", "0XFF"])
        left = f"{operand(rng)} + {k}"
        r = rng.random()
        o = other(rng)
        mulafter = rng.choice([" * 2", "", "", ""])
        if r < .35:
            lines.append(f"{ind}x = ({left}) - {o}{mulafter};")
        elif r < .55:
            lines.append(f"{ind}x = {left} - {o}{mulafter};")
        elif r < .65:
            lines.append(f"{ind}return {left} - {o};")
        elif r < .75:
            lines.append(f"{ind}y = foo(a, {left} - {o}, c);")
        elif r < .83:
            lines.append(f"{ind}y = bar({left}) - {o};")
        elif r < .9:
            lines.append(f"{ind}y = t + ({left}) - {o};")
        else:
            lines.append(f"{ind}y = ({left}) + {o};")
    return [f"s32 f(s32 a, s32 b) {{\n" + "\n".join(lines) + "\n}\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"constant_term_regroup.variants": args}
