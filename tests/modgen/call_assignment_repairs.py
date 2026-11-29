"""Generators for call_assignment_repairs.variants: `v = e; call(v, ...)` staged assignments (up to two, `+=`/`-=` chains) before a call, and
`call((v = e), ...)` embedded assignments, around random statements."""
from modgen.wave21a_common import ARCHES, block, finish, header, pick_name, simple


def src(rng):
    names = ["a", "b", "c", "n", "r"]
    types = {n: rng.choice(["s32", "s32", "u32", "int", "u32"] if rng.random() < .9 else ["s32", "u16", "s16"]) for n in names}
    decl = "".join(f"  {types[n]} {n};\n" for n in names)
    body = []
    if rng.random() < .5:
        body.append(simple(rng, names))
    for _ in range(rng.randint(1, 3)):
        v = rng.choice(["a", "b", "c"])
        o = rng.choice(["b", "c", "n"])
        kind = rng.random()
        if kind < .5:
            first = rng.choice([f"{v} = {o} + 1;", f"{v} = {o} * 2;", f"{v} = 5;", f"{v} = {o};", f"{v} = {v} + 1;", f"{v} = get(1);", f"{v} += {o};"])
            second = rng.choice(["", "", f"{v} += 2;", f"{v} -= {o};", f"{v} = {o} + 3;", f"{v} += {o} + 1;", f"{o} = 1;"])
            call = rng.choice([f"show({v}, 1);", f"put({v});", f"r = pick({v}, {o});", f"many({v}, {o}, 1);", f"many(1, {v}, {o});", f"note({v});", f"tick({v}, {v});", f"{v} = get({v});",
                               f"out({v}, {o} + 1);", f"out({o}, {v});"])
            body += [first] + ([second] if second else []) + [call]
        elif kind < .8:
            e = rng.choice([f"{o} + 1", f"{o} + 2", f"{o} * 3", "7", f"{o} & 3", "get(1)", f"{o} + {v}", f"{o}"])
            call = rng.choice([f"show(({v} = {e}), 1);", f"put(({v} = {e}));", f"r = pick(({v} = {e}), {o});", f"note(({v} = {e}));", f"many(({v} = {e}), {o}, 2);",
                               f"tick(({v} = {e}), {o});", f"{v} = get(({v} = {e}));", f"out(1, ({v} = {e}));"])
            body.append(call)
        else:
            body.append(block(rng, names, 1, lo=1, hi=2))
    if rng.random() < .3:
        body.append("if (x) {\n" + "\n".join(body[-3:]) + "\n}")
    text = f"void h(s32 x) {{\n{decl}" + "\n".join(body) + "\n}\n"
    return finish(rng, text)


def args(rng):
    return [src(rng), pick_name(rng), header(rng, always=("show", "put", "get", "pick", "many", "note", "tick", "out")), rng.choice(ARCHES)]


FUNCTIONS = {"call_assignment_repairs.variants": args}
