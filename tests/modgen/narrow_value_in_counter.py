"""Generators for narrow_value_in_counter (tests/module_diff.py): a colour local and loop counters in a draw routine."""
from . import jcommon


def case(rng):
    kind = rng.choice(["u16", "u8", "s16", "u16", "s32"])
    n, i, j = rng.choice([("c", "i", "j"), ("colour", "a", "b")])
    decls = [f"    s32 {i};", f"    {rng.choice(['s32', 'u32', 'int'])} {j};", f"    {kind} {n};"]
    rng.shuffle(decls)
    if rng.random() < .1:
        decls.append(rng.choice([f"    u8 {n};", f"    s32 {n};", f"    s16 {n}; "]))
    sets = rng.choice([f"{n} = 0xFF;", f"{n} = 0xFF;", f"{n} += 1;", f"{n}++;", f"{n} == 3;", f"{n}  =  7;"])
    body = [f"    {sets}" if rng.random() < .9 else f"    f({n});",
            f"    set_colour(gfxp, {n}, {n}, {n});",
            f"    for ({i} = 0; {i} < 6; {i}++) {{",
            f"        for ({j} = 0; {j} < 15; {j}++) {{",
            f"            text[{j}] = {i} + {j};",
            "        }", "    }"]
    extras = [f"    keep({j});", f"    {j} = 3;", f"    p = &{j};", f"    p = &{n};", "    goto out;", f"    {n} = {rng.randint(1, 9)};", f"    use({n});",
              f"    {i} = 2;", f"    h(({kind}){n});"]
    for _ in range(rng.randint(0, 3)):
        body.insert(rng.randint(0, len(body)), rng.choice(extras))
    src = f"void draw(Gfx **gfxp, u16 id) {{\n" + "\n".join(decls) + "\n\n" + "\n".join(body) + "\n}\n"
    src = jcommon.mutate(rng, src, [("for (", ["while (", "for ("]), ("\n    s32", ["\n    s32 ", "\n\ts32"])], .05, .05)
    return [src, rng.choice(["draw"] * 12 + ["x"])]


FUNCTIONS = {"narrow_value_in_counter.variants": case, "narrow_value_in_counter.rewrites": case}
