"""Generators for statement_group_orders (tests/module_diff.py): runs of one-line assignments in m2c's layout."""

LOCALS = ["x", "y", "z", "w", "p", "q"]
GLOBALS = ["D_80001000", "gCursor", "D_80002000"]


def stmt(rng, cursor):
    k = rng.random()
    a, b = rng.choice(LOCALS), rng.choice(LOCALS)
    if k < .3:
        return f"{a} = {rng.choice(['0', '1', 'arg0', 'arg1', b, f'{b} + 1', f'{b} * 3'])};"
    if k < .4:
        return f"{a} {rng.choice(['+=', '-=', '|=', '<<='])} {rng.choice(['1', b, 'arg0'])};"
    if k < .5:
        return f"{rng.choice(GLOBALS)} = {rng.choice(['0', a, f'{a} + 4', 'arg0'])};"
    if k < .6:
        return f"{a} = {rng.choice(GLOBALS)};"
    if k < .7:
        return f"*(s32 *) ({a} + {rng.choice(['0', '4', '8'])}) = {rng.choice(['0', b, 'arg1'])};"
    if k < .75:
        return f"M2C_FIELD({a}, s32 *, {rng.choice(['0', '4', '8'])}) = {rng.choice(['0', b])};"
    if k < .8:
        return f"{a} = {b}->next;"
    if k < .84:
        return f"{a} = tbl[{b}];"
    if k < .87:
        return rng.choice([f"{a}++;", f"{a} = f({b});", "volatile s32 q = 1;", "return;", f"if ({a}) {{", "s32 t = 3;", f"{a} == {b};"])
    if cursor:
        return rng.choice([f"gCursor = p + {rng.choice(['4', '8', '0x10'])};", f"*(s32 *) (p + {rng.choice(['0', '4'])}) = {rng.choice(['0', 'arg1'])};",
                           "p = gCursor;", f"((T *) p)->m = {rng.choice(['0', 'x'])};"])
    return f"{a} = {b};"


def args(rng):
    cursor = rng.random() < .4
    lines = ["void f(s32 arg0, s32 arg1, s32 *out)", "{"]
    for v in rng.sample(LOCALS, rng.randint(2, 6)):
        lines.append("    " + rng.choice([f"s32 {v};", f"s32 {v};", f"s32 *{v};", f"T *{v};"]))
    n = rng.randint(2, 8)
    ind = "    "
    for i in range(n):
        s = stmt(rng, cursor)
        if rng.random() < .08:
            ind = rng.choice(["    ", "        ", "  "])
        if rng.random() < .05:
            lines.append("")
        lines.append(ind + s)
    lines.append("}")
    src = "\n".join(lines)
    if rng.random() < .9:
        src += "\n"
    return [src, rng.choice(["f"] * 25 + ["nope"])]


FUNCTIONS = {"statement_group_orders.variants": args}
