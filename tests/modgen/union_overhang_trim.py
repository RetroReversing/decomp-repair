"""Generators for union_overhang_trim: a frame union with an overhanging view, and out-of-order `spXX` spill locals."""
import random


def src(rng):
    elem = rng.choice(["f32", "f32", "f32", "s16", "u8"])
    cnt = rng.choice([6, 6, 6, 8, 2])
    lead = rng.choice([4, 4, 2, 3])
    low = rng.choice([3, 3, 1, 2])
    other = rng.choice(["s16 angles[3];", "", "f32 more[2];"])
    fields = rng.choice([f"{elem} pad[{lead}];\n      {elem} lower[{low}];", f"{elem} head;\n      {elem} lower[{low}];", f"{elem} pad[{lead}];\n      {elem} tail;", f"{elem} pad[{lead}];\n      f32 lower[{low}];"])
    view = rng.choice(["bounds", "bounds", "bounds"])
    var = rng.choice(["workspace", "w"])
    uses = []
    for _ in range(rng.randint(1, 4)):
        field = rng.choice(["lower", "lower", "pad", "head", "tail", "nope"])
        form = rng.choice([f"[{rng.choice(['0', '2', 'i', '0x1', '010', 'i + 1', '1'])}]", "", f"[ {rng.choice(['0', '1'])} ]"])
        uses.append(rng.choice([f"{var}.{view}.{field}{form} = r;", f"{var}.{view}.{field}{form} -= r;", f"f32 *q = {var}.{view}.{field};", f"use({var}.{view}.{field}{form});", f"{var} . {view} . {field}{form} = 1;"]))
    spills = []
    for name in rng.sample(["spEC", "sp147", "spE4", "sp12E", "sp00", "spFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "spE4"], rng.randint(0, 4)):
        spills.append(rng.choice([f"void *{name};", f"char {name};", f"register s32 {name};", f"struct S *{name};", f"unsigned int {name};", f"s32 {name}, y;"]))
    s = (f"void sweep(void *arg0, f32 r) {{\n  union\n  {{\n    {other}\n    {elem} data[{cnt}];\n    struct\n    {{\n      {fields}\n    }} {view};\n  }} {var};\n"
         + "".join(f"  {sp}\n" for sp in spills) + "".join(f"  {u}\n" for u in uses) + f"  use({var}.data, 0);\n}}\n")
    if rng.random() < .1:
        s = s.replace("  union", "  {\n  s32 x;\n  } z;\n  union", 1)
    return s


def args(rng):
    return [src(rng), rng.choice(["sweep"] * 9 + ["other"])]


def spill_args(rng):
    return args(rng)


FUNCTIONS = {"union_overhang_trim.variants": args, "union_overhang_trim.spill_order": spill_args}
