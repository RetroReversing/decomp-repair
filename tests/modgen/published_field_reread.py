"""Generators for published_field_reread: `t = E; F = t;` and its three siblings in a block, with a pointer local used afterwards."""

LOADS = ["obj->current", "M2C_FIELD(obj, void **, 0x50)", "D_80001234", "*(void **) (obj + 8)", "*(void **) ((s32 *) obj + 8)", "obj->a->b", "foo()", "obj->current + 1"]
LVALUES = ["obj->previous", "M2C_FIELD(obj, void **, 0x54)", "arr[2]", "*q", "D_80005678", "x", "next->link", "i++"]


def args(rng):
    t = rng.choice(["next", "next", "t"])
    E = rng.choice(LOADS[:5] if rng.random() < .85 else LOADS)
    F = rng.choice(LVALUES[:5] if rng.random() < .85 else LVALUES)
    shape = rng.choice(["a", "b", "c", "d"])
    stmts = {"a": [f"{t} = {E};", f"{F} = {t};"], "b": [f"{F} = {E};", f"{t} = {F};"], "c": [f"{t} = {F} = {E};"], "d": [f"{F} = {t} = {E};"]}[shape]
    use = rng.choice([f"{t}->link = 0;", f"M2C_FIELD({t}, s32 *, 0x4C) = 0;", "other();", f"foo({t});", f"{t}();"])
    decl = rng.choice([f"void *{t};", f"void *{t};", f"s32 {t};", f"volatile void *{t};", f"void *a, *{t};", f"s32 *{t};"])
    body = [decl] + stmts + [use]
    if rng.random() < .25:
        body = [decl] + ["if (c) {"] + stmts + [use] + ["}"] + ([f"{stmts[0]}"] if rng.random() < .3 else [])
    if rng.random() < .25:
        body.append(rng.choice(LOADS[:2]) and (f"{t} = {E};" if rng.random() < .5 else f"{F} = {t};"))
    src = "void func_80001(void *obj) {\n    " + "\n    ".join(body) + "\n}\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"published_field_reread.variants": args}
