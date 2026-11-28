"""Generators for comma_flag_condition_repairs: m2c's `if (!(A) || (var_v0 = 1, !(B))) { var_v0 = 0; } return var_v0;`."""


def args(rng):
    v = rng.choice(["var_v0", "var_v0", "flag"])
    c1 = rng.choice(["1", "1", "0x1", "-1", "2"])
    c0 = rng.choice(["0", "0", "0x0", "3"])
    a = rng.choice(["f(x)", "g(a, b)", "x == 1", "(p->q)", "foo(bar(1))"])
    b = rng.choice(["h(y)", "y != 0", "k()", "z"])
    terms = [f"!({a})", f"({v} = {c1}, !({b}))"]
    if rng.random() < .25:
        terms.insert(1, f"!({rng.choice(['m()', 'n == 2'])})")
    if rng.random() < .1:
        terms[0] = f"({terms[0]})"
    if rng.random() < .1:
        terms[-1] = f"(({v} = {c1}, !({b})))"
    if rng.random() < .08:
        terms[0] = f"{a}"
    if rng.random() < .08:
        terms[-1] = f"({v} = {c1}, ({b}))"
    if rng.random() < .08:
        terms[-1] = f"({v} = {c1}, !({v}))"
    sep = rng.choice([" || "] * 6 + ["||", " ||\n        "])
    ind = rng.choice(["    ", "    ", "\t", ""])
    ret = v if rng.random() < .93 else "other"
    decl = rng.choice([f"    s32 {v};\n"] * 5 + ["", f"    s32 {v}, w;\n", f"    s32 *{v};\n"])
    shape = f"{ind}if ({sep.join(terms)}) {{\n{ind}    {v} = {c0};\n{ind}}}\n{ind}return {ret};\n"
    if rng.random() < .1:
        shape = shape.replace("{\n", "{ ", 1)
    pre = ""
    if rng.random() < .3:
        pre = f"{ind}if (q) {{\n{ind}    r = 1;\n{ind}}}\n"
    src = f"s32 f(s32 x, s32 y) {{\n{decl}{pre}{shape}}}\n"
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"comma_flag_condition_repairs.variants": args}
