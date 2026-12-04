"""Generators for identity_lifetime_repairs: the exact zero-identity shape `z = (u32)a ^ (u32)c; z ^= (u32)c; z ^= (u32)a;
c = (u32)c + (u32)(s16)v * z;` in a function whose operands are dominated definitions or parameters, with calls around it as
anchors and decoys (extra uses of the scratch, escapes, macros, parameter/local clashes, other architectures)."""


def pick(rng, items):
    return rng.choice(items)


def function(rng):
    z, a, c, v = rng.sample(["zero", "z", "a", "b", "c", "ctx", "val", "tmp", "w"], 4)
    params = []
    locals_ = [f"u32 {z};"]
    defs = []
    for var, ty in ((a, "u32"), (c, "u32"), (v, "s32")):
        r = rng.random()
        if r < .45:
            params.append(f"{ty} {var}")
        else:
            locals_.append(f"{ty} {var};")
            if rng.random() < .85:
                defs.append(f"{var} = {pick(rng, ['5', 'g()', '7 + k'])};")
            if rng.random() < .1:
                defs.append(f"{var} = {var} + 1;")
    if rng.random() < .1:
        params.append(f"u32 {z}")
    cast = pick(rng, ["(u32)", "(unsigned int)", "(u32)", "(u32) "])
    pattern = (f"{z} = {cast}{a} ^ {cast}{c};\n{z} ^= {cast}{c};\n{z} ^= {cast}{a};\n{c} = {cast}{c} + {cast}(s16){v} * {z};\n")
    if rng.random() < .06:
        pattern = pattern.replace(f"{z} ^= {cast}{a};", f"{z} ^= {cast}{c};", 1)
    before = "".join(f"{pick(rng, ['work', 'init'])}({pick(rng, ['k', '1', a])});\n" for _ in range(rng.randint(0, 2)))
    after = "".join(f"{pick(rng, ['work', 'done', 'emit'])}({pick(rng, ['k', '2', c])});\n" for _ in range(rng.randint(0, 3)))
    extra = pick(rng, ["", "", "", "", f"use({z});\n", f"p = &{c};\n", f"use(&{a});\n", "if (k) {\n    step();\n}\n", "{\n    step();\n}\n"])
    first = pick(rng, [extra + before, before + extra])
    plist = ", ".join(["int k"] + params)
    return f"void f({plist}) {{\n" + "".join(x + "\n" for x in locals_) + "\n".join(defs) + "\n" + first + pattern + after + "}\n"


HEADERS = ["typedef unsigned int u32;\ntypedef int s32;\ntypedef short s16;\n"] * 8 + [
    "", "#define u32 unsigned\n", "typedef unsigned long u32;\ntypedef int s32;\ntypedef short s16;\n", "#define work(x) x\n"]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", pick(rng, HEADERS), pick(rng, ["mips"] * 6 + ["ppc", "x86", "arm", "thumb", None, "sparc"])]


FUNCTIONS = {"identity_lifetime_repairs.variants": args}
