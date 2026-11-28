"""Generators for field_read_condition_local: a player-update shaped function with a field read in an `if` condition and again in its body."""


def field(obj, off, ty="s16"):
    return f"((Field_{ty} *) (((char *) {obj}) + {off}))->v"


def args(rng):
    obj = rng.choice(["obj", "obj", "p"])
    off = rng.choice(["0x7A", "0x7a", "122", "0x10"])
    ty = rng.choice(["s16", "s16", "u8", "f32"])
    f = field(obj, off, ty)
    other = field(obj, rng.choice([off, off, off, "0x7C"]), ty)
    other_obj = field(rng.choice([obj, obj, "q"]), off, ty)
    cond = rng.choice([f"(gMode == 0) && ({f} == 1)", f"{f} == 1", f"(gMode == 0) && ({f} == 1)", f"{f} == 1", f"consume({f})", f"{f}", f"gMode && {f} > 3", f"1 <= {f}", f"{f} != gX", f"({f}) < 2"])
    inner = rng.choice([f"if (gLevel == {rng.choice([f, f, f, f, other, other_obj])}) {{\n            fast({obj});\n        }}"] * 6 + [f"x = {f} + 1;", "fast(obj);",
                        f"{f} = 3;", f"{f} += 1;", f"y = {f};\n        z = {f};", f"{f}++;", f"--{f};", f"w = {f} == 2;"])
    step = rng.choice(["step(obj);"] * 6 + [f"{f} = 3;", f"{f} >>= 1;", "u = 1;"])
    after = rng.choice([f"    if ({f} >= 2) {{\n        slow({obj});\n    }}\n", "", f"    r = {f};\n"])
    decl = rng.choice(["    s32 i;\n", "", "    s32 i;\n    s16 obj_field_7A;\n"])
    brace = rng.choice([" {"] * 5 + ["\n    {", ""])
    body = f"        {step}\n        {inner}\n" if brace else f" {step}"
    ifs = f"    if ({cond}){brace}\n{body}" + ("    }\n" if brace.strip() else "")
    second = ""
    if rng.random() < .3:
        second = f"    if ({f} == 4) {{\n        a = {f};\n    }}\n"
    src = f"void update(void *{obj})\n{{\n{decl}{ifs}{second}{after}}}\n"
    if rng.random() < .05:
        src = src.replace("0x7A", "07", 1)
    return [src, "update" if rng.random() < .96 else "x"]


FUNCTIONS = {"field_read_condition_local.variants": args}
