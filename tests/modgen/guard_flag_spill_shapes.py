"""Generators for guard_flag_spill_shapes (tests/module_diff.py): a collision-sweep shape with struct copies, flag guards, counters and float temporaries."""


def args(rng):
    types = rng.choice(["s32", "int", "u16", "u32"])
    decls = f"    {types} cnt;\n    {rng.choice(['s32', 'u16'])} n;\n    u32 flag;\n    f32 temp_fa0;\n    f32 temp_fa0_3;\n    f32 temp_fa1;\n    f32 d;\n    s32 *p;\n"
    if rng.random() < .3:
        decls += "    f32 temp_fa1_2;\n    f32 y;\n"
    parts = []
    for _ in range(rng.randint(1, 5)):
        parts.append(rng.choice([
            "    *((s32 *) &sp10) = *((s32 *) &arg1->v);\n    *((s32 *) &sp14) = *((s32 *) arg1);\n    y = arg1[1];\n",
            "    *((Vec *) p) = *((Vec *) vec);\n    *((Vec *) q) = *((Vec *) vec);\n    y = vec[1];\n",
            "    *((Vec *) p) = *((Vec *) vec);\n    vec[1] = 2;\n    y = vec[1];\n",
            "    if (cnt < n) {\n        cnt = 0;\n        h(cnt);\n    }\n",
            "    cnt = 0;\n    if (cnt < n) {\n        h(1);\n    }\n",
            "    { n = 0; }\n    if (n < cnt) {\n        h(2);\n    }\n",
            "    flag = (g(1))->v & 4;\n    if (((g(1))->v & 4) != 0) {\n        h(flag);\n    }\n    if (((g(1))->v & 4) < n) {\n        h(3);\n    }\n",
            "    flag = x->v & 8;\n    if (((a->b)->v & 8) < n) { h(0); }\n",
            "    temp_fa0 = f1 - f2;\n    d = r - d;\n    k(temp_fa0 * 2);\n",
            "    temp_fa0_3 = f3 - f4;\n    r = temp_fa0_3 - d;\n    q = r * x;\n    s = r * y;\n",
            "    temp_fa1 = g1 - g2;\n    temp_fa1_2 = g3 - g4;\n    d = temp_fa0 - temp_fa1_2;\n    e = d * x;\n    k(e);\n",
            "    h(1);\n", "    temp_fa0 = a - b;\n    d = temp_fa0 - d;\n    e = d * z;\n    f = d * w;\n",
        ]))
    src = f"void f(s32 *arg1)\n{{\n{decls}{''.join(parts)}}}\n"
    if rng.random() < .05:
        src = src.replace("f32 temp_fa0;", "u32 temp_fa0;", 1)
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"guard_flag_spill_shapes.variants": args}
