"""Generators for loop_offset_copy_reuse (tests/module_diff.py): an allocation statement reading a count local three times, then a `for (i = 0; i < B; i++)` loop reading records as `E[i]`."""


def args(rng):
    n = rng.choice(["n", "n", "cnt"])
    i = rng.choice(["i", "i", "j"])
    ty = rng.choice(["s32", "s32", "int", "u32", "unsigned int", "signed  int", "u8"])
    reads = rng.choice([f"{n} * sizeof(Out) + {n} * sizeof(Out) + {n} * sizeof(In)", f"{n} * 4 + {n}", f"{n} * 3 + {n} * 2 + {n}", f"{n}++ * 3 + {n} + {n}", f"{n} = {n} + {n} + {n}"])
    stmt = rng.choice([f"p->buf = alloc({reads});", f"p->buf = alloc({reads});", f"x = {reads};"])
    bound = rng.choice([f"p->count", f"{n}", "10", f"p->count + 1"])
    step = rng.choice([f"{i}++"] * 6 + [f"++{i}", f"{i} += 1", f"{i} += 2", f"{i}--"])
    init = rng.choice([f"{i} = 0"] * 8 + [f"{i} = 1"])
    cond = rng.choice([f"{i} < {bound}"] * 8 + [f"{i} <= {bound}"])
    recs = rng.choice(["p->src->items", "s->items", "arr", "p->buf", "q.items", "p -> src -> items"])
    lines = [f"p->buf[{i}].a = D_ONE;", f"p->buf[{i}].b = {recs}[{i}].y;", f"p->w = {recs}[{i}];", f"sum += D_TWO * D_ONE;", f"{recs}[{i}].z = 1;", f"p->x = {recs}[{i} + 1];"]
    body = "\n        ".join(rng.sample(lines, rng.randint(1, 4)))
    extra = rng.choice([""] * 10 + [f"if ({i} > 3) break;", f"{i} = 0;", "lab:", "if (x) continue;", "return;"])
    if extra:
        body += "\n        " + extra
    brace = rng.choice(["{"] * 10 + [""])
    loop = f"    for ({init}; {cond}; {step}) {brace}\n        {body}\n    }}" if brace else f"    for ({init}; {cond}; {step})\n        {body};"
    mid = rng.choice([""] * 6 + [f"    {i} = 3;\n", f"    p->n = {i};\n"])
    decls = f"    {ty} {i};\n    {ty} {n};\n" if rng.random() < .93 else f"    {ty} {i};\n"
    ext = rng.choice(["extern f32 D_ONE;\n", "extern f32 D_ONE;\nextern float D_TWO;\n", "extern s32 D_ONE;\n", ""])
    src = f"{ext}void init(Player *p, Src *s)\n{{\n{decls}    {n} = s->count;\n    {stmt}\n{mid}{loop}\n}}\n"
    return [src, rng.choice(["init"] * 25 + ["zz"])]


FUNCTIONS = {"loop_offset_copy_reuse.variants": args}
