"""Generators for allocator_shape_repairs: pointer stores `p[0] = N;` (constant_index_temporary), straight-line calls after a literal
guard initialisation (balanced_call_references), and the pointer-address shapes of allocator_call_guards (balanced_pointer_calls)."""


def pick(rng, items):
    return rng.choice(items)


def function(rng):
    ptrs = rng.sample(["p", "q", "out", "buf"], rng.randint(1, 3))
    decls = []
    for p in ptrs:
        decls.append(pick(rng, [f"u32 *{p};", f"s32 *{p};", f"int *{p};", f"unsigned int *{p};", f"u8 *{p};", f"u32 {p};"]))
    decls.append("int flag;")
    if rng.random() < .5:
        decls.append("s32 mode;")
    if rng.random() < .3:
        decls.append("u8 obj[8];")
        decls.append(f"u8 *cur;")
    body = []
    if rng.random() < .8:
        body.append(f"flag = {pick(rng, ['0', '1', '5', '0x10'])};")
    if rng.random() < .3:
        body.append(f"mode = {pick(rng, ['2', '3'])};")
    if rng.random() < .25:
        body.append("cur = &obj;")
    for _ in range(rng.randint(2, 7)):
        r = rng.random()
        if r < .35:
            p = pick(rng, ptrs)
            body.append(f"{p}[0] = {pick(rng, ['1', '0x20', '7u', '300'])};")
        elif r < .65:
            body.append(f"{pick(rng, ['work', 'init', 'done', 'work'])}({pick(rng, ['', 'flag', '1', 'mode', 'flag, 2'])});")
        elif r < .72:
            body.append(f"{pick(rng, ptrs)}[1] = 3;")
        elif r < .8:
            body.append(pick(rng, ["if (mode) {", "}", "step();", "goto out;", "x = work(2);", "flag++;"]))
        elif r < .9:
            body.append(f"if (flag) {{ {pick(rng, ptrs)}[0] = 4; work(1); }}")
        else:
            body.append(f"({pick(rng, ptrs)})[0] = 3;")
    src = "void f(int n) {\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n}\n"
    return src


HEADERS = ["", "", "", "", "#define work(x) init(x)\n", "#define step() flag++\n", "#define K 3\n", "#define __repair_constant_index 1\n", "#define __repair_call_balance 1\n"]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    if rng.random() < .05:
        src = src.replace("\n", " asm(\"nop\");\n", 1)
    return [src, "f" if rng.random() < .97 else "g", pick(rng, HEADERS)]


def args2(rng):
    return args(rng)[:2]


FUNCTIONS = {"allocator_shape_repairs.variants": args, "allocator_shape_repairs.balanced_calls": args, "allocator_shape_repairs.indices": args2}
