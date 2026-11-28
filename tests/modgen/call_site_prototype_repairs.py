"""Generators for call_site_prototype_repairs (tests/module_diff.py): callees declared `()` called with floats, words and pointers."""
from . import common


def arg(rng):
    return rng.choice(["1.0f", "0.5", ".25f", "2e-3f", "(f32) x", "temp_f0", "fl", "fl * 2.0f", "-fl", "n", "&n", "buf", "NULL", "arr[1]", "fa[2]", "1",
                       "sinf(fl)", "M2C_FIELD(p, f32 *, 8)", "M2C_FIELD(p, s32 *, 8)", "fl & 3", "n + 1", "p", "(s32) fl", "f2()", "-sinf(fl)", "a, b"])


def source(rng, name):
    ret = rng.choice(["void", "f32", "s32", "void *", "f32 ", "unsigned int"])
    protos = "".join(f"{rng.choice(['void', 'f32', 's32', 'void *', 'f32 *', 'char'])} {c}();{rng.choice(['', ' /* c */'])}\n"
                     for c in rng.sample(["g", "h", "sinf", "f2"], rng.randint(1, 4)))
    if rng.random() < .1:
        protos += "void g(s32);\n"
    sig = rng.choice(["s32 n, f32 fl", "f32 fl, void *p", "s32 n, f32 *p", "void"])
    decls = rng.choice(["    f32 temp_f0;\n    s32 *buf;\n    u8 arr[4];\n    f32 fa[4];\n", "    f32 temp_f0 = 1.0f;\n    s32 *buf;\n", "    f32 fl;\n    void *p;\n"])
    callee = lambda: rng.choice(["g", "g", "h", "sinf", "f2"])
    calls = "".join(f"    {callee()}({', '.join(arg(rng) for _ in range(rng.choice([1, 1, 2, 3])))});\n" for _ in range(rng.randint(0, 4)))
    return f"{protos}\n{ret} {name}({sig}) {{\n{decls}{calls}}}\n"


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"call_site_prototype_repairs.variants": args}
