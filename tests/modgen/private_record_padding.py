"""Generators for private_record_padding (tests/module_diff.py): a function opening with a padded private record."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def make(rng):
    pads = rng.choice([2] * 8 + [1, 3])
    inner = ["        s32 x;"]
    for p in range(pads):
        inner.insert(rng.randint(0, len(inner)), "        u32 pad%s%s;" % (rng.choice("ABC"), p))
    rec = rng.choice(["rec", "r"])
    lines = ["    struct {", *inner, "    } %s;" % rec]
    lines += [rng.choice(["    s32 arr[4];"] * 4 + ["    Foo arr[2];"] * 3 + ["    s32 arr[0];", "    s32 arr;"])]
    lines += ["    volatile s32 a;", "    volatile s32 b;"][:rng.choice([0, 1, 2, 2, 2, 2, 2, 2])]
    use = rng.random()
    lines.append("    %s.x = 1;" % rec if use < .8 else rng.choice(["    foo(%s);" % rec, "    %s = sizeof(%s);" % (rec, rec), "    bar = %s .y;" % rec]))
    src = wrap(rng, NAME, "\n".join(lines))
    if rng.random() < .1:
        src = src.replace("{\n    struct", "{\n\n    struct")
    t = rng.choice(["0x20", "32", "0x18", "0x8"])
    d = rng.choice([8, 8, 8, 4, 16])
    base = int(t, 0)
    c = rng.choice(["0x%x" % (base + d), "%d" % (base + d), "%d" % (base + d)]) if rng.random() < .97 else rng.choice(["0x1", "0%o" % (base + d)])
    rows = [(" ", "addiu $sp, $sp, -%s" % t, "addiu $sp, $sp, -%s" % c)] if rng.random() < .97 else []
    if rows and rng.random() < .05:
        rows[0] = (" ", rows[0][1] + " ", rows[0][2])
    header = rng.choice(["", "", "s32 padA0;\n", "u32 padB1; u32 padA0;", "struct s { int padC; };"])
    return [src, NAME if rng.random() < .95 else "other", rows] + ([header] if rng.random() < .8 else [])


FUNCTIONS = {"private_record_padding.variants": make}
