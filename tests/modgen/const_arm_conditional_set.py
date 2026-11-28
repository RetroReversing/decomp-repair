"""Generators for const_arm_conditional_set.variants: a constant set and conditionally overwritten, or the else form."""
CONDS = ["flag != 0", "flag", "!flag", "!(flag)", "a < b", "x == y", "(flag)", "a && b", "!(a <= b)", "flag != 0 ", "f(x) > 2", "n >= 0x10",
         "!a || b", "!()", "*p == 1", "a->b != NULL", "!  ( flag )", "!!flag", "!((flag))"]
CONSTS = ["4", "0x10", "0", "1u", "10L", "0Xff", "07"]
EXPRS = ["D_801002BA", "x + 1", "5", "g(3)", "*p", "temp_v0 ? 1 : 2", "0x20"]


def arm(rng, v, e):
    return rng.choice([f"{{ {v} = {e}; }}", f"{{\n        {v} = {e};\n    }}", f"{v} = {e};", f"{{{v} = {e};}}", f"{{ {v} = {e}; {v}++; }}",
                       f"{{ {v} = {e}; // c\n    }}"])


def stmt(rng):
    v = rng.choice(["n", "n", "m"])
    kind = rng.random()
    cond = rng.choice(CONDS)
    e = rng.choice(EXPRS)
    k = rng.choice(CONSTS)
    sp = rng.choice(["\n    ", " ", "\n"])
    if kind < .5:
        v2 = v if rng.random() < .9 else "m"
        return f"{rng.choice(['', 'y = 1; ', '{ ', '} ', 'if (a) { }'])}{v} = {k};{sp}if ({cond}) {arm(rng, v2, e)}"
    if kind < .85:
        v2 = v if rng.random() < .9 else "m"
        kk = rng.choice(CONSTS + [e])
        return f"if ({cond}) {arm(rng, v, e)}{rng.choice([' ', chr(10) + '    '])}else {arm(rng, v2, kk)}"
    return f"if ({cond}) {arm(rng, v, e)}"


def variants(rng):
    parts = [stmt(rng) for _ in range(rng.randint(1, 3))]
    body = "\n    ".join(parts)
    src = f"void f(void) {{\n    int n;\n    {body}\n}}\n"
    if rng.random() < .04:
        src = src.replace("if (", "if(", 1)
    if rng.random() < .03:
        src = src.replace("int n;", "int n;\n#if 1")
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"const_arm_conditional_set.variants": variants}
