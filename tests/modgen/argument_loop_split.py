"""Generators for argument_loop_split (tests/module_diff.py): `while ((v = E) != K)` loops where v is a call argument."""


def variants(rng):
    v = rng.choice(["lookup", "val", "x"])
    ty = rng.choice(["s32", "s32", "u16", "u32", "int", "unsigned short"])
    loops = []
    for _ in range(rng.randint(1, 3)):
        kind = rng.choice(["arg", "arg", "noarg", "cmp", "arg2", "nested"])
        cond = rng.choice([f"while (({v} = *key) != 0xffff)", f"while (({v} = *(list++)) != 0xffff) ", f"while ( ( {v} = next() ) != 0 )",
                           f"while (({v} == 1) != 0)"])
        body = {"arg": f"note({v}, table);", "noarg": "note(table);", "cmp": f"if (*(u16 *)(list + 4) == (u16){v}) {{ hit(key); }}",
                "arg2": f"note(t, {v}, 2);", "nested": f"if (a) {{ note({v}); }}"}[kind]
        loops.append(f"    {cond} {{\n        {body}\n    }}")
        if rng.random() < .4:
            loops.append(rng.choice([f"    {v} = 3;", f"    use({v});", f"    p->{v} = 1;", f"    q.{v}++;"]))
    decl = f"    {ty} {v};"
    extra = rng.choice(["", f"    {ty} {v}_arg;", "    volatile s32 z;", "    asm(\"nop\");", f"    s32 other, {v}2;"])
    src = f"void walk(u16 *key, u16 *list, s32 table)\n{{\n{decl}\n{extra}\n" + "\n".join(loops) + "\n}\n"
    if rng.random() < .15:
        src = f"    {ty} {v};\n" + src
    return [src, "walk" if rng.random() < .95 else "none"]


FUNCTIONS = {"argument_loop_split.variants": variants}
