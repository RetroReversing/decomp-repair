"""Generators for stack_record_repairs: m2c's spNN locals passed by address, and `s32 argN, f64 argM` padding."""


def source(rng):
    base = rng.choice([0x10, 0x18, 0x20])
    layout = rng.choice([
        [("s32", 0), ("s32", 4), ("s32", 8), ("s32", 12), ("f64", 16)],
        [("s32", 0), ("s32", 4), ("f64", 8)],
        [("s32", 0), ("u8", 4), ("u8", 5), ("s16", 6)],
        [("s32", 0), ("s32", 8)],
        [("s32", 0), ("void *", 4), ("f32", 8), ("f64", 16)],
        [("s32", 0), ("s32", 4)],
    ])
    names = [(t, f"sp{base + o:X}") for t, o in layout]
    if rng.random() < .1:
        names.append(("s32", names[0][1]))
    decls = "".join(f"    {t} {n};\n" for t, n in names)
    stores = "".join(f"    {n} = arg{i};\n" for i, (t, n) in enumerate(names[:-1]))
    stores = stores[::-1] if False else stores
    first = names[0][1] if rng.random() > .1 else "spZZ"
    amp = f"&{first}"
    extra = "" if rng.random() > .2 else f"\n    h(&{names[-1][1]});"
    sig = rng.choice(["s32 arg0, s32 arg1, s32 arg2, s32 arg3, f64 arg4, s32 arg5, f64 arg6", "s32 arg0, f64 arg1", "s32 arg0, s32 arg1, f64 arg2",
                      "f64 arg0, s32 arg1", "void", "s32 arg0, f64 arg1, s32 arg2, f64 arg3", "int a, b"])
    body = f"{decls}{stores}    if (g({amp}) == 0) {{\n        x();\n    }}{extra}\n    return {names[-1][1]};\n"
    if rng.random() < .1:
        body = body.replace("arg1", "arg5")
    return f"s32 f({sig}) {{\n{body}}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"stack_record_repairs.variants": args}
