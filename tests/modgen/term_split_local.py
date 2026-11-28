"""Generators for term_split_local (tests/module_diff.py): `dst = a - K + G;` sites with extern globals."""
from .wave5_l_common import wrap

NAME = "func_80001234"
EXT = ["extern s32 g0;", "extern u8 g1;", "extern const int g2;", "extern unsigned short g3;", "extern float g4;", "extern s32 g5, g6;",
       "extern volatile unsigned  char g7;", "extern  long g8;"]
GL = ["g0", "g1", "g2", "g3", "g4", "g5", "g7", "g8", "q"]


def make(rng):
    body = ["    s32 t;", "    s32 v;"] if rng.random() < .8 else []
    for _ in range(rng.randint(0, 5)):
        c = rng.random()
        if c < .7:
            body.append(rng.choice(["    ", "\t", ""]) + "%s%s=%s%s %s %s %s %s;%s" % (
                rng.choice(["v", "t", "w", "term0", "g0"]), rng.choice([" ", ""]), rng.choice([" ", ""]),
                rng.choice(["t", "v", "w", "a", "term1"]), rng.choice(["-", "+"]), rng.choice(["1", "0x10", "200", "07"]),
                rng.choice(["+", "-"]), rng.choice(GL), rng.choice(["", " ", " // c"])))
        else:
            body.append("    v = t + 1;")
    pre = "\n".join(rng.sample(EXT, rng.randint(0, 4))) + "\n"
    src = wrap(rng, NAME, "\n".join(body), pre=pre if rng.random() < .6 else "")
    header = "\n".join(rng.sample(EXT, rng.randint(0, 3))) if rng.random() < .7 else ""
    return [src, NAME if rng.random() < .95 else "other", header]


FUNCTIONS = {"term_split_local.variants": make}
