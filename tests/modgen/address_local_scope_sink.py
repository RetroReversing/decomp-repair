"""Generators for address_local_scope_sink (tests/module_diff.py)."""
from .wave3_m_common import func

DECLS = ["s32 *entries = (s32 *) (&sym);", "Rec *rec = &record;", "u8 *p = (u8 *) &D_80001000;", "s32 * q = &tbl ;",
         "struct S *s = (struct S *)(&g);", "char *c = &name;", "s32 *e = &a[0];", "int *z = foo();"]
USES = ["p = (index << 2) + (char *) {v};", "x = {v}->f;", "foo({v});", "{v}[i] = 1;", "y = *{v};", "k = {v} + 1;"]
CHANGES = ["{v} = other;", "{v}++;", "foo(&{v});", "{v} += 4;"]


def variants(rng):
    decl = rng.choice(DECLS)
    var = decl.split("=")[0].replace("*", " ").split()[-1]
    use = lambda: rng.choice(USES).format(v=var)
    lead = rng.choice(["", "    s32 i;\n", "    s32 i;\n    u8 *w = 0;\n", "    int a = 1;\n"])
    inner_lead = rng.choice(["", "        s32 t;\n", "        s32 t = 1;\n        int u;\n"])
    parts = ["    " + decl, lead.rstrip("\n") if lead else None]
    loop = rng.choice(["while (i < 4) {", "for (i = 0; i < 4; i++) {", "if (arg0) {"])
    body = ["        i++;"]
    if rng.random() < .8:
        body.append("        if (i == 2) {\n" + inner_lead + "            " + use() + "\n" + (
            "            " + use() + "\n" if rng.random() < .5 else "") + "        }")
    if rng.random() < .15:
        body.append("        " + use())
    if rng.random() < .15:
        body.append("        " + rng.choice(CHANGES).format(v=var))
    outer = "    if (arg1) {\n" if rng.random() < .5 else ""
    close = "    }\n" if outer else ""
    text = "\n".join(p for p in parts if p) + "\n"
    src = outer + text + "    " + loop + "\n" + "\n".join(body) + "\n    }\n" + close
    return [func(rng, src.rstrip("\n")), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"address_local_scope_sink.variants": variants}
