"""Generators for tested_load_else_copy (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def site(rng, v):
    load = rng.choice(["obj->head", "*pp", "a->b->c", "g->x + 1", "obj->head", "*pp", "f(1)->x", "arr[1]->n", "x"])
    cond = rng.choice([f"{v} == NULL", f"{v}==0", f"! {v}", f"!{v}", f"{v} == NULL", f"{v} == NULL", f"{v} != NULL", f"{v} == 1"])
    first = rng.choice([f"{v} = obj;", f"{v} = {v}->next;", "x = 1;", f"{v} = obj; while ({v}->prev != NULL) {v} = {v}->prev;"])
    ind = rng.choice(["    ", "", "\t"])
    arm = f"{{ {first} }}" if rng.random() < .8 else f"{{\n{ind}    {first}\n{ind}}}"
    tail = rng.choice(["", "", "", "", "", "", "", " else { y = 2; }", "\nelse y = 3;"])
    return f"{ind}{v} = {load};\n{ind}if ({cond}) {arm}{tail}"


def variants(rng):
    v = rng.choice(["v", "cur", "p"])
    decl = rng.choice([f"    struct Obj *{v};", f"    u8 *{v};", f"    struct Obj *{v};", f"    u8 *{v};", f"    unsigned char *{v};", f"    return *{v};", f"    s32 {v};", f"    const char  *  {v} ;", f"    goto *{v};", ""])
    body = [decl, "    " + site(rng, v)]
    if rng.random() < .5:
        body = [decl, f"    struct Obj *{v};", "    " + site(rng, v)] if rng.random() < .0 else body
    if rng.random() < .3:
        body.append("    " + site(rng, v))
    if rng.random() < .15:
        body.append(f"    s32 {v}_loaded; {v}_loaded = 1;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"tested_load_else_copy.variants": variants}
