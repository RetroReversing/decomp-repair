"""Generators for folded_entry_fence (tests/module_diff.py): `var_a1 = 0 * 8;` beside `var_v1 = 0;` pairs in both orders."""
NAME = "run"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 4)):
        k = rng.choice(["0", "1", "0x10", "4", "2"])
        op = rng.choice(["*", "<<", ">>", "&", "|", "+", "-", "/", "%"])
        left, right = (k, rng.choice(["8", "3", "0x2"])) if rng.random() < .5 else (rng.choice(["8", "3", "0x2"]), k)
        if rng.random() < .1:
            left = rng.choice(["7", "9"])
            right = rng.choice(["7", "9"])
        ind = rng.choice(["    ", "\t", "  "])
        tgt = rng.choice(["var_a1", "a", "v"])
        ent = rng.choice(["var_v1", "v", "a", tgt, left])
        pair = [f"{ind}{tgt} = {left} {op}{rng.choice([' ', ''])}{right};\n", f"{rng.choice([ind, ind, '  '])}{ent} = {rng.choice([k, k, k + 'u', '5'])};\n"]
        if rng.random() < .5:
            pair.reverse()
        if rng.random() < .15:
            pair.insert(1, "\n")
        lines += pair
        lines.append(rng.choice(["", "    foo();\n", "    // c\n"]))
    src = "void " + NAME + "(void)\n{\n" + "".join(lines) + "}\n"
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"folded_entry_fence.variants": variants}
