"""Generators for call_count_repairs.variants: a decrement (`n--`, `--n`, `n -= 1`, `n = m - 1`), scalar updates, then a void call that takes
the count among its arguments (and so a helper `__repair_call_count`), with literal arguments left fixed."""
from modgen.wave21a_common import ARCHES, block, finish, header, pick_name, simple


def src(rng):
    names = ["n", "m", "i", "t", "r"]
    types = {k: rng.choice(["s32", "s32", "int"] if rng.random() < .93 else ["u32", "s16"]) for k in names}
    decl = "".join(f"  {types[k]} {k};\n" for k in names)
    body = []
    if rng.random() < .4:
        body.append(simple(rng, names))
    for _ in range(rng.randint(1, 2)):
        n, m = rng.choice(["n", "i"]), rng.choice(["m", "t"])
        dec = rng.choice([f"{n}--;", f"--{n};", f"{n} -= 1;", f"{n} = {m} - 1;", f"{n} = {m} - 1;", f"{n}--"])
        mid = rng.choice([[], [], [f"{m} += 2;"], [f"{m} = t + 1;", "r = 3;"], [f"{n}++;"], ["r = get(1);"], [f"t = {n} + 1;"], [f"{m} = r - 1;"], ["r *= 2;"]])
        call = rng.choice([f"show(1, {n});", f"note({n});", f"many({n}, 1, 2);", f"many(0x10, {n}, 2);", f"out({n}, {m});", f"tick({n}, 3);", f"fill(p, {n});",
                           f"go({n}, p, 4);", f"out({n}, {n});", f"draw(s, {n});", f"note({n} + 1);", f"r = pick({n}, 1);", f"put({n});", f"many({n}, {m}, {m});"])
        body += [dec] + mid + [call]
    if rng.random() < .25:
        body.append(block(rng, names, 1, lo=1, hi=2))
    if rng.random() < .25:
        body = ["if (x) {\n" + "\n".join(body) + "\n}"]
    params = rng.choice(["s32 x, u8 *p, char *s", "s32 x, u8 *p, char *s", "s32 x, char *p"])
    text = f"void h({params}) {{\n{decl}" + "\n".join(body) + "\n}\n"
    if rng.random() < .04:
        text = text.replace("int", "int p3;", 1) if False else text.replace("{\n", "{\n  s32 p3;\n", 1)
    return finish(rng, text)


def args(rng):
    return [src(rng), pick_name(rng), header(rng, always=("show", "put", "note", "many", "tick", "fill", "go", "out", "draw")), rng.choice(ARCHES)]


FUNCTIONS = {"call_count_repairs.variants": args}
