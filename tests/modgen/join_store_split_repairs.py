"""Generators for join_store_split_repairs (tests/module_diff.py): m2c's `T = G + k` on each arm and `G = T;` at the join."""
from . import common


def feed(rng, g, t, ind):
    r = rng.random()
    if r < .45:
        return f"{ind}{t} = {g} {rng.choice(['+', '-'])} {rng.randint(1, 3)};"
    if r < .75:
        return f"{ind}{t} = {g};\n{ind}{t} {rng.choice(['+=', '-=', '|=', '<<='])} {rng.randint(1, 3)};"
    if r < .85:
        return f"{ind}{t} = {g};{rng.choice(['', ' ', chr(10) + ind])}{t} += {rng.choice(['1', 'a'])};"
    if r < .93:
        return f"{ind}{t} = a + {rng.randint(1, 3)};"
    return f"{ind}{t} = {g} & 0xFF;"


def source(rng):
    g = rng.choice(["gSceneType", "gMode"])
    t = rng.choice(["var_s1", "var_v0"])
    ind = "    "
    out = ["void f(s32 a) {", f"{ind}{rng.choice(['u8', 's32', 'int', 'register s32'])} {t};"]
    if rng.random() < .1:
        out[-1] = f"{ind}u8 {t}, {g};" if rng.random() < .5 else f"{ind}u8 other;"
    label = rng.choice(["block_13", "J"]) if rng.random() < .5 else None
    n = rng.choice([1, 2, 2, 2, 3])
    arms = []
    for i in range(n):
        first = rng.random() < .5
        arms.append(feed(rng, g, t, ind * 2))
    out.append(f"{ind}if (a) {{")
    out.append(arms[0])
    for i, arm in enumerate(arms[1:]):
        lbl = f"A{i}:\n" if label and rng.random() < .6 else ("block_%d:\n" % i if rng.random() < .3 else "")
        out.append(f"{ind}}} else {{\n{lbl}{arm}")
    out.append(f"{ind}}}")
    if label and rng.random() < .8:
        out.append(f"{ind}if (b) {{ {t} = {g} + 1; }} else {{ goto A0; }}\n{ind}goto {label};" if rng.random() < .7
                   else f"{ind}if (b) {{\n{ind*2}{t} = {g} - 2;\n{ind}}} else {{\n{ind*2}goto {rng.choice(['A0', 'A1', 'Q'])};\n{ind}}}\n{ind}goto {label};")
    if rng.random() < .15:
        out.append(f"{ind}x = 1;")
    lab = f"{label}: " if label and rng.random() < .85 else ""
    out.append(f"{lab}{ind if not lab else ''}{g if rng.random() < .93 else 'gOther'} = {t};")
    tail = rng.choice(["", "", "    z = 2;", "    case 3:\n    x = 1;", "    return;", f"    use({t});", "other:\n    y = 2;"])
    if tail:
        out.append(tail)
    if rng.random() < .08:
        out.append(common.c_text(rng, 4))
    out.append("}")
    text = "\n".join(out)
    return text


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"join_store_split_repairs.variants": variants}
