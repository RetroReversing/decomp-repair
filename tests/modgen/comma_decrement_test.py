"""Generators for comma_decrement_test (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    lv = rng.choice(["*p", "p->count", "obj.n", "arr[2]", "M2C_FIELD(p, s32 *, 4)", "x", "p -> n", "*(p + 1)", "f(x)->a", "(*q)->v", "a[i]++"])
    t, n = rng.choice([("temp_v0", "temp_v1"), ("t", "n"), ("a", "a")])
    sign = rng.choice(["-", "-", "+"])
    op1, op2 = rng.choice([("<", "<"), (">=", ">"), ("==", "!="), ("<=", "<=")])
    join = rng.choice(["||", "||", "&&"])
    sp = rng.choice(["", " "])
    cond = f"({t} {op1} {rng.choice(['0', '-1', 'K', '1'])}) {join} ({lv}{sp}={sp}{n},{sp}({n} {op2} {rng.choice(['0', '-1', 'K'])}))"
    if rng.random() < .15:
        cond = rng.choice(["a || b", f"{t} < 0 || ({lv} = {n}, {n} < 0)", f"({t} < 0) || ({lv} = {n})"])
    pre = [f"{t} = {lv};", f"{n} = {t} {sign} 1;"]
    if rng.random() < .1:
        pre[1] = f"{n} = {t} - 2;"
    ind = rng.choice(["    ", "\t", ""])
    body = [f"{ind}{pre[0]}{rng.choice(['', ' '])}\n{ind}{pre[1]}\n{ind}if ({cond}) {{ x = 1; }}"]
    if rng.random() < .15:
        body.insert(0, f"{rng.choice(['s32', 'int'])} {rng.choice([t, n])};")
    if rng.random() < .1:
        body.append(f"y = {n};")
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"comma_decrement_test.variants": variants}
