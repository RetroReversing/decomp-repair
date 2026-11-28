"""Generators for slot_helper_repairs: `T = (i * 4) + TABLE;` with a pointer-to-pointer local."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    kind = rng.choice(["Foo **", "s32 **", "char *", "Bar  * *", "Foo\t**", "void ***"])
    decls = ["    %sT;" % kind if not kind.endswith(" ") else "    %sT;" % kind]
    if rng.random() < .3:
        decls.append("    s32 TABLE;")
    if rng.random() < .2:
        decls.append("    f32 arr[2];")
    expr = rng.choice(["(i * 4) + TABLE", "TABLE + i * 4", "TABLE + (i * 8)", "(i*4)+TABLE", "(i * 4) + 5", "i + TABLE", "TABLE + i * 4 + 1", "(i * 4) + i"])
    body = decls + noise(rng, rng.randint(0, 1))
    body.append("    T = %s;" % expr)
    if rng.random() < .6:
        body.append("    g(a, b, *T, %s, %s);" % (rng.choice(["1.0f", "2.5f", "3.f", "1.0f"]), rng.choice(["10.0f", "1.0f", "x"])))
    body += noise(rng, rng.randint(0, 2))
    pre = "inline static s32 __repair_slot(void) {}\n" if rng.random() < .03 else rng.choice(["", "extern s32 TABLE[];\n"])
    return [wrap(rng, NAME, "\n".join(body), pre=pre), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"slot_helper_repairs.variants": make}
