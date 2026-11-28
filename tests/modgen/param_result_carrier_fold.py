"""Generators for param_result_carrier_fold (tests/module_diff.py): a parameter reused as the narrowed return value of a flag local."""
from . import common


def source(rng):
    ind = "    "
    k = rng.choice(["0", "0", "0", "1", "010", "0x1"])
    m = rng.choice(["0xFF", "0xFF", "0xFF", "0xFFu", "1", "0xffff"])
    kk = rng.choice([k, k, k, "(" + k + ")", k + "U", "(" + k + " )"])
    flag = rng.choice(["var_s1", "flag"])
    car = rng.choice(["arg1", "arg1", "arg1", "arg1", "arg0", "a"])
    out = ["s32 f(void *arg0, s32 arg1) {", ind + f"s32 {flag};", ind + "u32 temp_a0;", ""]
    out.append(f"{ind}{flag} = {rng.choice([k, k, k, '2'])};")
    if rng.random() < .3:
        out.append(f"{ind}temp_a0 = arg1 & 0xFFFF;")
    out.append(f"{ind}{car} = {kk} & {m};" if rng.random() < .93 else f"{ind}{car} = 3;")
    out.append(f"{ind}if (temp_a0 >= 3) {{")
    d = rng.choice([ind, ind + ind])
    if rng.random() < .8:
        out.append(f"{d}    if (temp_a0 > 9) {{\n{d}        {flag} = {rng.choice(['1', '5', 'foo()'])};\n{d}        g(arg0);\n{d}    }}")
    if rng.random() < .1:
        out.append(f"{d}    g({car});")
    out.append(f"{d}    {car} = {rng.choice([flag] * 7 + ['q'])} & {rng.choice([m] * 6 + ['0xF'])};" if rng.random() < .95 else f"{d}    g(1);")
    if rng.random() < .15:
        out.append(f"{d}    return 3;")
    out.append(f"{ind}}}")
    if rng.random() < .25:
        out.append(f"{ind}if (temp_a0 > 99) {{\n{ind}    {flag} = 4;\n{ind}}}")
        if rng.random() < .6:
            out.append(f"{ind}if (temp_a0 > 3) {{\n{ind}    {car} = {flag} & {m};\n{ind}}}")
    if rng.random() < .1:
        out.append(f"{ind}x = {car};")
    if rng.random() < .1:
        out.append(common.c_text(rng, 3))
    out.append(f"{ind}return {rng.choice([car] * 12 + ['arg0', 'other'])};")
    out.append("}")
    return "\n".join(out) + "\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"param_result_carrier_fold.variants": variants}
