"""Generators for frame_struct_unwrap (tests/module_diff.py): a function declaring a hand-built frame struct and using its members."""
from . import common

MEMBERS = [("s32", "texture"), ("GfxPair *", "start"), ("s32", "unused"), ("volatile s32", "vertexTransform"), ("u8", "emit"),
           ("u8", "padding[7]"), ("s32", "count"), ("u32", "flags"), ("unsigned char", "b"), ("Foo *", "ptr")]


def source(rng):
    ind = rng.choice(["    ", "\t"])
    mem = rng.sample(MEMBERS, rng.randint(2, 6))
    fields = [f"{t} {n};" for t, n in mem]
    if rng.random() < .05:
        fields[0] = fields[0].rstrip(";")
    vol = "volatile " if rng.random() < .1 else ""
    sep = rng.choice([" ", "\n" + ind * 2])
    out = [f"void f(s32 a3, u8 a1, Foo *p) {{" if rng.random() < .9 else "void f(register s32 a3, void (*cb)(int, int), u8 a1) {"]
    out.append(f"{ind}{vol}struct {{{sep}{sep.join(fields)}{sep}}} state;")
    if rng.random() < .5:
        out.append(f"{ind}u32 savedSpace[8];")
    if rng.random() < .4:
        out.append(f"{ind}s32 local;")
    names = [n.split("[")[0] for _, n in mem]
    scalars = [n for (t, n) in mem if "[" not in n]
    for _ in range(rng.randint(1, 6)):
        n = rng.choice(names)
        r = rng.random()
        if r < .3:
            out.append(f"{ind}state.{rng.choice(scalars)} = {rng.choice(['a3', 'a1', '0', 'local'])};")
        elif r < .5:
            out.append(f"{ind}call(a1, state.{n}, &state.{rng.choice(names)});")
        elif r < .6:
            out.append(f"{ind}local = a3;" if rng.random() < .7 else f"{ind}local = a1;")
        elif r < .7:
            out.append(f"{ind}x = state . {n} + local;")
        elif r < .75:
            out.append(f"{ind}foo(&state);")
        elif r < .8:
            out.append(f"{ind}q = state;")
        elif r < .85:
            out.append(f"{ind}state.nothing = 1;")
        elif r < .9:
            out.append(f"{ind}{rng.choice(names)} = 3;")
        else:
            out.append(f"{ind}use(state.{n}, savedSpace[1]);")
    if rng.random() < .15:
        out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"frame_struct_unwrap.variants": variants}
