"""Generators for clamp_arm_stores (tests/module_diff.py): m2c's merged clamp stores in the comma, goto and float shapes."""


def site(rng, k):
    form = rng.random()
    ind = rng.choice(["    ", "    ", "\t", "  "])
    var = rng.choice(["var_v0", "temp_a1", f"var_v{k}"])
    kk = rng.choice([0xDC, 0x10, 255, 7, 0, 9] * 4 + ["010"])
    hexs = rng.random() < .5
    lo = f"-0x{kk:X}" if hexs and isinstance(kk, int) else f"-{kk}"
    hi = f"0x{kk:X}" if hexs and isinstance(kk, int) else f"{kk}"
    suf = rng.choice(["", "", "U", "u"])
    dst = rng.choice(["dst", "o->x", "*p", f"arr[{k}]"])
    x = rng.choice(["(s16) x", "x", "(s32) temp_t0", "y"])
    if form < .35:
        hi1 = rng.choice([hi, hi, "0x7F"])
        return (f"{ind}{var} = {lo}{suf};\n{ind}if ({x} < {lo} || ({var} = {hi1}{suf}, (({x} < {hi1}) == 0))) {{\n{ind}    {dst} = {var};\n{ind}}}\n").replace("if (" + x + " <", "if ((" + x + " <", 1).replace(f"{lo} ||", f"{lo}) ||", 1) if rng.random() < .5 else \
               f"{ind}{var} = {lo}{suf};\n{ind}if ({x} < {lo} || ({var} = {hi}{suf}, (({x} < {hi}) == 0))) {{\n{ind}    {dst} = {var};\n{ind}}}\n"
    if form < .7:
        try:
            k1 = (int(str(kk), 0) if str(kk)[0:2] != "01" else 8) + rng.choice([1, 1, 1, 2])
        except ValueError:
            k1 = 9
        k1s = f"0x{k1:X}" if hexs else str(k1)
        kt = lo.lstrip("-")
        junk = f"{ind}    {{ junk(); }}\n" if rng.random() < .3 else ""
        return (f"{ind}{var} = {lo}{suf};\n{ind}if ({x} >= {lo}{suf}) {{\n{ind}    if ({x} >= {k1s}) {{\n{ind}        {var} = {hi}{suf};\n{ind}        goto L{k};\n{ind}    }}\n"
                f"{ind}}} else {{\n{junk}{ind}L{k}:\n{ind}    {dst} = {var};\n{ind}}}\n")
    lowf = rng.choice(["-0.5625f", "(-0.5625f)", "-1.0", "-3"])
    highf = rng.choice(["0.5625f", "0.5625f", "1.0", "3"])
    t = rng.choice(["temp_fv0", "v"])
    return (f"{ind}{var} = {lowf};\n{ind}if (({t} < {lowf}) || (({var} = {highf}, {t} > {highf}))) {{\n{ind}    {dst} = {var};\n{ind}}}\n")


def args(rng):
    n = rng.randint(1, 4)
    body = "".join(site(rng, k) for k in range(n))
    src = "void f(s16 x) {\n    s32 y;\n" + body + "    return;\n}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


FUNCTIONS = {"clamp_arm_stores.variants": args}
