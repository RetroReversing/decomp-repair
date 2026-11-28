"""Generators for unsigned_double_bias_fold (tests/module_diff.py): m2c's unsigned-to-double expansion with a literal or pool bias."""
from . import common

BIASES = ["4294967296", "4294967296.0", "4294967296.000", "0x1p32", "D_80100880", "temp_fs1", "other", "4294967295.0"]


def site(rng, i):
    dst, src = rng.choice(["var", "var_f2", "sp18"]) + str(i), rng.choice(["temp", "temp_v0", "s.f", "arg0"])
    bias = rng.choice(BIASES)
    cast = rng.choice(["", "", "(s32) ", "(int)"])
    body = f"{dst} += {bias};"
    if rng.random() < .6:
        body = "{ " + body + " }"
    elif rng.random() < .1:
        body = "{ " + body
    pre = ""
    if bias == "temp_fs1":
        pre = rng.choice([f"temp_fs1 = D_80100880;\n    ", f"temp_fs1 = D_80100880;\n    temp_fs1 = D_80100888;\n    ", ""])
    return pre + f"{dst} = (f64) {src};\n    if ({cast}{src} < 0) {body}"


def source(rng):
    sites = "\n    ".join(site(rng, i) for i in range(rng.randint(1, 3)))
    return "f64 f(s32 temp) {\n    " + sites + "\n    " + common.c_text(rng, 2) + "\n}\n"


ASM = ["", "ldc1 $f2, %lo(D_80100880)($at)", "lui $at, %hi(D_80100880)\nldc1 $f4, %lo( D_80100880 )($at)", "ldc1 $f2, %lo(other)($at)", "ldc1 $f2, %lo(D_80100888)($at)", None]


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), rng.choice(ASM)]


FUNCTIONS = {"unsigned_double_bias_fold.variants": variants}
