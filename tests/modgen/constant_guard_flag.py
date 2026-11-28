"""Generators for constant_guard_flag (tests/module_diff.py): the module's own test function, varied."""
from . import common

NAMES = ["f", "func_80001000"]


def source(rng, name):
    ind = rng.choice(["  ", "  ", "    ", "\t"])
    live = rng.choice(["block_247", "L_live", "out"])
    dead = rng.choice(["block_245", "L_dead", "zero"])
    n = rng.choice([3, 3, 3, 2, 4])
    copies = "".join(f"{ind*3}((Field_f32 *) (((char *) out) + {4 * k}))->v = sp{rng.choice(['28', '2C', '30', '34'])};\n" for k in range(n))
    if rng.random() < .15:
        copies += f"{ind*3}{rng.choice(['x = 1;', 'goto other;', '{ y = 2; }'])}\n"
    guard = f"{ind*3}if (0 == 0)\n{ind*3}{{\n{ind*4}goto {dead};\n{ind*3}}}\n"
    if rng.random() < .05:
        guard = guard.replace("0 == 0", "1 == 1")
    kind = rng.choice(["Vec", "Vec", "Vec", "Other"])
    structs = (f"typedef struct\n{{\n  f32 x;\n  f32 y;\n  f32 z;\n}} Vec;\n" if rng.random() < .93 else "") + "typedef struct { f32 v; } Field_f32;\n"
    if rng.random() < .1:
        structs = structs.replace("Field_f32", "Field")
    defs = "".join(f"#define {a} {b}\n" for a, b in (("sp28", "start[0]"), ("sp2C", "start[1]"), ("sp30", "start[2]"),
                                                      ("sp180", rng.choice(["hit[0]", "hit[ 1 ]", "hit[08]", "other"]))) if rng.random() < .95)
    flagname = "found" + rng.choice(["", "", "", "_"])
    extra = f"  int {flagname};\n" if rng.random() < .15 else ""
    first = rng.choice(["  best = limit;\n", "  best = limit;\n", "  if (p == 0) { best = 1; }\n", "  p = 0;\n  best = 2;\n"])
    after = rng.choice([f"{ind*2}*(({kind} *) other) = *(({kind} *) (&sp180));\n", f"{ind*2}*(({kind} *) other) = *(({kind} *) (&sp180));\n",
                        f"{ind*2}*(({kind} *) other) = *(({kind} *) (&sp180));\n{ind*2}*((Vec *) out) = *((Vec *) (&sp28));\n", ""])
    ret = rng.choice(["return 1;", "return 1;", "return 2;", "return x + 1;"])
    dead_ret = rng.choice(["return 0;", "return 0;", "return 3;"])
    return (f"typedef float f32;\n{structs}{defs}"
            f"int {name}(void *p, void *out, void *other, f32 limit)\n{{\n  f32 start[3];\n  f32 hit[3];\n  f32 best;\n{extra}{first}"
            f"  if (p != 0)\n  {{\n{ind}if (best == limit)\n{ind}{{\n{guard}{copies}{ind*3}goto {live};\n{ind}}}\n{after}"
            f"{ind}{live}:\n{ind}{ret}\n  }}\n  {dead}:\n  {dead_ret}\n}}\n")


def variants(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .97 else "zz"), name]


FUNCTIONS = {"constant_guard_flag.variants": variants}
