"""Generators for matched_prototype_repairs (tests/module_diff.py): candidate prototypes against selected callee definitions."""
TYPES = ["short", "int", "unsigned short", "unsigned int", "s16", "u16", "s32", "u32", "u8", "s8", "unsigned char", "signed", "short int",
         "float", "char", "Other", "int *"]


def args(rng):
    callee = rng.choice(["helper", "helper", "other"])
    n = rng.choice([1, 1, 2, 2, 3, 0])
    pt = [rng.choice(TYPES[:12] if rng.random() < .85 else TYPES) for _ in range(n)]
    dt = [rng.choice(TYPES[:12] if rng.random() < .9 else TYPES) for _ in range(n + (rng.random() < .05))]
    rt, dr = rng.choice(["short", "int", "u16", "void", "s32"]), rng.choice(["int", "short", "u32", "void", "char", "s32"])
    named = rng.random() < .5
    proto = f"{rng.choice(['', 'extern '])}{rt} {callee}({', '.join(t + (f' p{i}' if named else '') for i, t in enumerate(pt))});"
    defn = f"{rng.choice(['', 'static ', 'inline '])}{dr} {callee}({', '.join(f'{t} v{i}' if rng.random() > .03 else t for i, t in enumerate(dt))}){{return 3;}}"
    calls = ", ".join(rng.choice(["x", "(short)x", "1"]) for _ in range(n + (rng.random() < .05)))
    second = rng.random() < .4
    proto2 = "int two(unsigned short a);" if second else ""
    src = f"{proto} {proto2} int sample(int x){{{callee}({calls}); {'two(x);' if second else ''} return 1;}}"
    if rng.random() < .05:
        src += f" extern short {callee}(short);"
    header = rng.choice(["", "", "typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;",
                         "typedef unsigned char u8; typedef signed char s8;", "typedef short s32;", "#define int short",
                         "#if X\n#endif", f"short {callee}(short);", "#define other helper"])
    callees = defn + (" int two(int a){return a;}" if second and rng.random() < .8 else "")
    if rng.random() < .04:
        callees += defn
    if rng.random() < .03:
        callees = "#ifdef Q\n" + callees + "\n#endif"
    return [src, "sample", header, callees]


FUNCTIONS = {"matched_prototype_repairs.variants": args}
