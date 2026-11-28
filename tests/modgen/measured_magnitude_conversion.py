"""Generators for measured_magnitude_conversion (tests/module_diff.py): the KMC float rows and the m2c draft with the record-typed fields."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def variants(rng):
    ph, dp = rng.choice([(0x10, 0x14), (8, 12), (0x24, 0x28)])
    const = rng.choice(["D_80003000", "gHalf"])
    f = lambda v: rng.choice([str(v), hex(v), str(v)])
    target = ["c.lt.s $f2, $f0", "mov.s $f4, $f2", "nop", "bc1f .L80001040", f"swc1 $f2, {f(ph)}($a0)", "neg.s $f4, $f2", f"lui $at, %hi({const})",
              f"ldc1 $f0, %lo({const})($at)", "cvt.d.s $f2, $f4", "sub.d $f2, $f2, $f0", f"lwc1 $f0, {f(dp)}($a0)", "cvt.s.d $f2, $f2"]
    cand = ["c.lt.s $f2, $f0", "nop", "nop", "bc1f .L80001040", f"swc1 $f2, {f(ph)}($a0)", "neg.s $f6, $f2", "nop"]
    if rng.random() < .08:
        target[2] = "addiu $a1, $a1, 1"
    if rng.random() < .08:
        cand[5] = "neg.s $f4, $f2"
    n = max(len(target), len(cand))
    rows = [[" ", "nop", "nop"]] * rng.randint(0, 2)
    rows += [["|", ("  " if rng.random() < .1 else "") + (target[i] if i < len(target) else ""), cand[i] if i < len(cand) else ""] for i in range(n)]
    old, phase, mag = rng.choice([("temp_f0", "arg1", "var_f2"), ("a", "b", "c")])
    obj = "arg0"
    ty = rng.choice(["__repair_record_x", "__repair_record_B"])
    pho = rng.choice([f"{ph:x}", f"{ph:X}", f"{ph:x}"]) if rng.random() > .08 else f"{ph + 4:x}"
    dpo = f"{dp:x}" if rng.random() > .05 else f"{dp + 4:x}"
    sp = lambda: rng.choice([" ", "\n    ", "  "])
    body = (f"{old} = {phase};{sp()}(({ty} *){obj})->field_{pho} = {phase};{sp()}if ({phase} < 0.0f) {{{sp()}{mag} = -{phase};{sp()}}}{sp()}"
            f"return (({ty} *){obj})->field_{dpo} * (f32) ((f64) {mag} - {const});")
    decls = "".join(f"    f32 {v};\n" for v in (old, phase, mag) if rng.random() > .04)
    ext = rng.choice([f"extern f64 {const};\n"] * 8 + [""])
    pre = rng.choice([""] * 6 + ["/* c */ ", "#define zz 1\n"])
    src = wrap(rng, NAME, decls + "    " + body, ext + pre, "f32", f"void *{obj}, f32 {phase}")
    if rng.random() < .05:
        src = src.replace("volatile", "").replace("{\n", "{ goto x;\n", 1)
    header = rng.choice([""] * 8 + [f"#define {mag} 3", f"extern f64 {const};"])
    return [src, NAME, header, rows]


FUNCTIONS = {"measured_magnitude_conversion.variants": variants}
