"""Generators for repeated_block_scratch_reuse (tests/module_diff.py): per-axis scratch locals assigned in repeated blocks."""
from . import common


def source(rng):
    ind = rng.choice(["    ", "\t"])
    kind = rng.choice(["f32", "f32", "s32", "float", "u8", "unsigned int"])
    suffixes = rng.choice([["x", "y", "z"], ["_1", "_2", "_3"], ["1", "2"], ["x", "y"], ["X", "Y", "Z"]])
    stems = rng.sample(["a", "b", "c", "val"], rng.randint(1, 3))
    names = [s + x for s in stems for x in suffixes]
    out = [f"void f({kind} *out, {kind} *in) {{"]
    if rng.random() < .1:
        out.append(f"{ind}{kind} extra = 2;")
    per_line = rng.choice([1, 3, 99])
    for i in range(0, len(names), per_line):
        out.append(f"{ind}{kind} {', '.join(names[i:i + per_line])};")
    if rng.random() < .15:
        out.append(f"{ind}f32 *p;")
    for x in suffixes:
        group = [s + x for s in stems]
        for n in group:
            out.append(f"{ind}{n} = in[{rng.randint(0, 5)}] {rng.choice(['+', '*', '-'])} {rng.choice(['1', 'in[2]', 'extra'])};")
        if rng.random() < .1:
            out.append(f"{ind}{group[0]} = {group[0]} + 1;")
        derived = f"{ind}out->{'d' + x.strip('_')} = {' + '.join(group)};"
        if rng.random() < .6:
            d = "d" + x.strip("_")
            out.append(f"{ind}{kind} {d};" if False else f"{ind}tmp{x.strip('_')} = {' + '.join(group)};")
            out.append(f"{ind}out->{d} = tmp{x.strip('_')};")
        else:
            out.append(derived)
        if rng.random() < .3:
            out.append(f"{ind}use({rng.choice(group)});")
    if rng.random() < .2:
        out.insert(2, f"{ind}{kind} " + ", ".join(f"tmp{x.strip('_')}" for x in suffixes) + ";")
    if rng.random() < .1:
        out.append(f"{ind}for (i = 0; i < 2; i++) {{ }}")
    if rng.random() < .1:
        out.append(f"{ind}lab: x = 1;")
    if rng.random() < .15:
        out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"repeated_block_scratch_reuse.variants": variants}
