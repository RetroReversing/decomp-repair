"""Generators for permuter_macro_effects (tests/module_diff.py): header text with deref aliases, self-cast forwarders and unknown macros."""
from . import common

NAMES = ["REC", "GET", "FIELD", "PTR", "mat", "TMP", "ALIAS", "cur"]
LOCALS = ["a", "b", "x", "cur", "idx", "tmp"]


def define(rng, names):
    n = rng.choice(names)
    k = rng.random()
    if k < .25:
        body = rng.choice(["(*p)", "(*(Rec *)q)", "(*((Rec *)q))", "( * ( p ) )", "(*p + 1)", "(*" + rng.choice(names) + ")",
                           "(*(" + rng.choice(LOCALS) + "))", "(*f(x))", "(*p++)", "(*p ? 1 : 2)", "(**p)", "(*sizeof(p))", "(*p)(*q)"])
        return f"#define {n} {body}"
    if k < .6:
        params = rng.choice([["a"], ["a", "b"], ["a", "a"], ["x", "y", "z"], [""], ["1"]])
        plist = ",".join(params) if rng.random() < .5 else ", ".join(params)
        args = rng.choice([",".join(params), ", ".join(params), ",".join(params[::-1]), ",".join(params[:1])])
        cast = rng.choice(["Rec *", "Rec*", "Rec **", "s32", "Rec"])
        callee = n if rng.random() < .85 else rng.choice(names)
        body = rng.choice([f"(({cast}){callee}({args}))", f"(({cast}) {callee}({args}))", f"(({cast}){callee}({args})+1)", f"{callee}({args})"])
        return f"#define {n}({plist}) {body}"
    if k < .75:
        return f"#define {n} " + rng.choice(["1", "x + 1", "do { } while (0)", '"s"', "'c'", "a # b", "(*p) /* c */", "(*p) // c"])
    if k < .85:
        return f"#define {n} (*p) \\\n    "
    return f"#define {n}"


def text(rng):
    names = rng.sample(NAMES, rng.randint(2, 5))
    out = []
    for _ in range(rng.randint(0, 6)):
        k = rng.random()
        if k < .8:
            d = define(rng, names)
            out.append(rng.choice(["", " ", "\t"]) + d.replace("#define", rng.choice(["#define", "# define", "#  define"])))
        elif k < .9:
            out.append(common.c_text(rng, 4))
        else:
            out.append("#undef " + rng.choice(names))
    return rng.choice(["\n", "\n", "\r\n"]).join(out) + rng.choice(["", "\n"])


def args(rng):
    return [text(rng), rng.sample(LOCALS, rng.randint(0, 3))]


FUNCTIONS = {"permuter_macro_effects.transparent_macros": args}
