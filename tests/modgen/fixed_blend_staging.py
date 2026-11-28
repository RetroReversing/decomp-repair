"""Generators for fixed_blend_staging (tests/module_diff.py): the three-component blend of the module's docstring, with
the measured typedefs and M2C_FIELD macro, rows of target assembly with six mult and three sra lines, and mutations."""
from decomprepair import fixed_blend_staging as mod

HEADER = """typedef signed int s32;
typedef short s16;
typedef signed char s8;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))
"""


def rows(rng, good=True):
    mult = [(0, "mult $t0, $t1", 0)] * (6 if good else rng.randint(0, 7))
    sra = [(0, "sra $t2, $t3, 8", 0)] * (3 if good else rng.randint(0, 4))
    other = [(1, rng.choice(["addu $v0, $a0", "", None, "multu $a", "mult"]), 2) for _ in range(rng.randint(0, 3))]
    allrows = mult + sra + other
    rng.shuffle(allrows)
    return [list(r) for r in allrows]


def stage(i, off, t, v, a, b, gain, other, dst, bias, shift, rng):
    sep = rng.choice([" ", "\n    ", ""])
    return (f"{t} = (M2C_FIELD({a}, s16 *, {off}) * {gain}) + (M2C_FIELD({b}, s16 *, {off}) * {other});{sep}{v} = {t};{sep}"
            f"if ({t} < 0) {{ {v} = {t} + {bias}; }}{sep}M2C_FIELD({dst}, s16 *, {off}) = (s16) ({v} >> {shift});")


def args(rng):
    name = rng.choice(["blend"] * 15 + ["Foo::blend"])
    a, b, gain, other, dst = rng.sample(["a", "b", "gain", "other", "dst", "p", "q"], 5) if rng.random() < .85 else ["a", "a", "g", "o", "d"]
    sig = f"void {name}(void *{a}, void *{b}, s32 {gain}, s32 {other}, void *{dst})"
    if rng.random() < .1:
        sig = f"void {name}(void *{a}, void *{b}, s32 {gain}, s32 {other})"
    locs = ["t0", "t1", "t2", "v0", "v1", "v2"]
    if rng.random() < .1:
        locs[1] = locs[0]
    decl = "".join(f"    s32 {x};\n" for x in locs)
    ts, vs = (locs[:3], locs[3:]) if rng.random() < .9 else (locs[:3], locs[:3])
    bias, shift = rng.choice([("0xFF", "8"), ("255", "8"), ("0xFF", "8")]), rng.choice(["8", "0x8", "9"])
    bias = bias[0]
    stages = [stage(i, off, ts[i], vs[i], a, b, gain, other, dst, bias if rng.random() < .93 else "1", shift, rng)
              for i, off in enumerate((0, 2, 4))]
    body = decl + "    " + "\n    ".join(stages) + "\n"
    if rng.random() < .1:
        body = "    /* c */\n" + body
    if rng.random() < .05:
        body += "    return;\n"
    src = f"{rng.choice(['', '#define Q 1\n'])}{sig} {{\n{body}}}\n"
    header = HEADER
    if rng.random() < .15:
        header = rng.choice([HEADER.replace("typedef short s16;", "typedef int s16;"), HEADER.replace("(offset))", "(offset) + 1)"),
                             "", HEADER + "typedef int s32;\n", HEADER + "#define s32 int\n"])
    return [src, name if rng.random() < .95 else "x", rows(rng, rng.random() < .93), header]


def python(source, name, rows_, header=""):
    return mod.variants(source, name, [tuple(r) for r in rows_], header=header)


FUNCTIONS = {"fixed_blend_staging.variants": args}
WRAPPERS = {"fixed_blend_staging.variants": python}
