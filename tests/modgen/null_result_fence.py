"""Generators for null_result_fence: functions returning a tested pointer on success and NULL after the guard."""


def args(rng):
    ind = "    "
    conds = ["player != NULL"] + rng.sample(["player->type != NONE", "player->hp > 0", "x == 1", "(y)"], rng.randint(0, 2))
    if rng.random() < .1:
        conds.append("a || b")
    if rng.random() < .1:
        conds[0] = "(player != 0)"
    if rng.random() < .1:
        conds[0] = "q != NULL"
    cond = " && ".join(conds)
    store = rng.choice(["", f"{ind*2}other->flag = (u8) t;\n", f"{ind*2}other->flag = (s8) u;\n", f"{ind*2}other->flag = (u8) player;\n"])
    inner = f"{ind*2}foo(player);\n" + store
    if rng.random() < .4:
        inner = f"{ind*2}if (z) {{ return player; }}\n" + inner
    ret = rng.choice(["return player;", "return player;", "return q;"])
    locals_ = rng.choice([f"{ind}u8 t;\n{ind}s8 u;\n", f"{ind}u8 t;\n", ""])
    tail = rng.choice([f"{ind}return NULL;\n", f"{ind}return 0;\n", f"{ind}return NULL;\n", f"{ind}x = 1;\n"])
    rt = rng.choice(["Obj *", "void *", "void", "static Obj *"])
    src = f"{rt} func_80001(Obj *player) {{\n{locals_}{ind}if ({cond}) {{\n{inner}{ind*2}{ret}\n{ind}}}\n{tail}}}\n"
    if rng.random() < .05:
        src = src.replace("foo", "__repair_result", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"null_result_fence.variants": args}
