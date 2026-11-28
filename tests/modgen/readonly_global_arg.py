"""Generators for readonly_global_arg (tests/module_diff.py): extern integer words passed to calls."""

WORDS = ["gProbe", "gOther", "gCount", "gState"]
TYPES = ["s32", "u8", "unsigned int", "u16", "unsigned  short", "s16", "float"]
WRITES = ["{w} = 1;", "{w}++;", "--{w};", "{w} += 2;", "p = &{w};", "x = a & {w};", "x = a && {w};", "if ({w} == 1) x = 2;", "x = {w};", "s.{w} = 1;"]


def args(rng):
    words = rng.sample(WORDS, rng.randint(1, 3))
    ext = ""
    for w in words:
        t = rng.choice(TYPES)
        ext += f"extern {t} {w};\n"
        if rng.random() < .1:
            ext += f"extern const {t} {w};\n" if rng.random() < .5 else f"volatile {t} {w}z;\n"
    body = []
    for _ in range(rng.randint(1, 5)):
        parts = [rng.choice(words + words + [" " + words[0] + " ", "0", "x", "(" + words[0] + ")", "f(" + words[0] + ")"]) for _ in range(rng.randint(1, 4))]
        c = f"{rng.choice(['show', 'show', 'go', 'if'])}({', '.join(parts)});"
        if rng.random() < .15:
            c = "{ " + c + " }"
        body.append("  " + c)
        if rng.random() < .25:
            body.append("  " + rng.choice(WRITES).format(w=rng.choice(words)))
    src = ext + "void probe(s32 x, s32 a)\n{\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["probe"] * 15 + ["nope"]), ""]


FUNCTIONS = {"readonly_global_arg.variants": args}
