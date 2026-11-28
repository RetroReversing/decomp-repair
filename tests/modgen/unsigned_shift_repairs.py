"""Generators for unsigned_shift_repairs: `a = (b << N) + TAG;` on unsigned locals, with typedefs, macros and shadowing decoys."""
from decomprepair import unsigned_shift_repairs as _m


def args(rng):
    ty = rng.choice(["unsigned int"] * 12 + ["u32", "u32", "unsigned  int", "int", "unsigned char"])
    names = rng.sample(["a", "b", "c", "d", "tag", "w"], 4)
    decl = rng.choice([f"{ty} {names[0]}, {names[1]};", f"{ty} {names[0]};\n    {ty} {names[1]};", f"{ty} {names[0]}, {names[1]}, {names[2]};", f"{ty} *{names[0]}, {names[1]};"])
    stmts = []
    for _ in range(rng.randint(1, 5)):
        x, y = rng.choice([(names[0], names[1])] * 6 + [(names[1], names[0])] * 6 + [(names[0], names[0]), (names[2], names[1])])
        sh = rng.choice(["8", "16", "0x10", "1", "31"] * 3 + ["32", "0", "010", "08", "4u"])
        tag = rng.choice(["1", "0xFF", "3u", "7"] * 3 + ["0x100000000", "0", "07", "09", "0xFFFFFFFFu"])
        stmts.append(rng.choice(["{x} = ({y} << {s}) + {t};"] * 20 + ["{x} = ({y} << {s}) + {t}"] + ["{x}  =  ( {y}<<{s} ) +{t};", "foo({y}); {x} = ({y} << {s}) + {t};"]).format(x=x, y=y, s=sh, t=tag))
    extra = rng.choice(["", "", "", "", "", "", "", "&" + names[0] + ";", "(void)&" + names[1] + ";", f"M({names[0]});", "int a2 = 0;"])
    body = "\n    ".join(stmts + ([extra] if extra else []))
    if rng.random() < .1:
        body = "if (q) {\n        " + body + "\n    }"
    src = f"void f(int q) {{\n    {decl}\n    {body}\n}}\n"
    pre = rng.choice(["", "", "", "", "", "", "typedef unsigned int u32;\n", "typedef unsigned int u32;\n", "#define M(x) x\n", "#define tag 4\n", "#define K a\n", "#define unsigned long\n", "#pragma foo\n", "typedef unsigned int u32;\n", "typedef int u32;\n"])
    header = rng.choice(["", "", "typedef unsigned int u32;\n", "typedef  unsigned   int  u32;\n", "#define H 1\n"])
    if rng.random() < .04:
        src += "\n#define A \\\n 1\n"
    language = "c" if rng.random() < .93 else rng.choice(["cpp", None])
    bits = 32 if rng.random() < .93 else rng.choice([16, None])
    return [pre + src, rng.choice(["f"] * 14 + ["g"]), header, language, bits]


FUNCTIONS = {"unsigned_shift_repairs.variants": args}
WRAPPERS = {"unsigned_shift_repairs.variants": lambda s, n, h, language, bits: _m.variants(s, n, h, language=language, int_bits=bits)}
