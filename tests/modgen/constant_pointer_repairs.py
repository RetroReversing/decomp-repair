"""Generators for constant_pointer_repairs (tests/module_diff.py): a static helper returning an extern array, a local captured from it and a
call using `(local = helper(arg))->field`, with header typedefs, conditionals, macros and volatile aliases that make it refuse."""
from . import common

NAME = "func_80001000"


def variants(rng):
    ty = rng.choice(["Obj"] * 4 + ["struct Obj", "Thing"])
    tname = ty.replace("struct ", "")
    helper_ty = ty if rng.random() < .93 else "Other"
    arr = "gTable"
    helper = rng.choice(["get", "lookup"])
    form = rng.choice(["direct"] * 4 + ["identity"] * 4 + ["identity_bad"])
    if form == "direct":
        hbody = f"return {arr};"
    elif form == "identity":
        hbody = f"{ty} *r; int z = 0; if (p) r = {arr}; else r = {arr} + z; return r;"
    else:
        hbody = f"{ty} *r; int z = 0; if (p) r = {arr}; else r = p + z; return r;"
    statics = rng.choice(["static"] * 3 + ["static inline", "static static"])
    var, arg = rng.choice([("cur", "arg0")] * 5 + [("v", "a"), ("arg0", "arg0")])
    header = ""
    if rng.random() < .3:
        header += f"typedef struct {tname} {{ int x; }} {tname};\n"
    if rng.random() < .15:
        header += f"typedef volatile struct {{ int x; }} {rng.choice(['VObj', tname])};\n"
    if rng.random() < .1:
        header += "typedef volatile int vint;\ntypedef vint VObj;\n"
    if rng.random() < .1:
        header += "#if DEBUG\n"
        header += f"typedef int {tname};\n#endif\n"
    if rng.random() < .1:
        header += f"#define {rng.choice([helper, var, 'fld', 'call', 'zz'])} 1\n"
    decl = f"extern {ty} {arr}[];\n" if rng.random() < .95 else f"extern {ty} {arr}[4];\n"
    if rng.random() < .1:
        decl = "#ifdef X\n" + decl + "#endif\n"
    field = rng.choice(["fld", "x"])
    prior = f"    {var} = {helper}({arg});\n" if rng.random() < .93 else ""
    use = rng.choice([f"call(1, ({var} = {helper}({arg}))->{field}, 2);", f"call(({var} = {helper}({arg}))->{field});", f"x = ({var} = {helper}({arg}))->{field};",
                      f"call(g(({var} = {helper}({arg}))->{field}));", f"call(&{var}, ({var} = {helper}({arg}))->{field});"] if rng.random() < .1 else [f"call(1, ({var} = {helper}({arg}))->{field}, 2);", f"call(({var} = {helper}({arg}))->{field});"])
    extra = rng.choice([""] * 6 + [f"    use({arg});\n", f"    k = &{arg};\n", f"    k = &{var};\n", f"    k = {var};\n"])
    local_decl = f"    {ty} *{var};\n" if var != arg else ""
    if rng.random() < .1:
        local_decl = f"    volatile {ty} *{var};\n"
    params = f"{ty} *{arg}" if rng.random() < .95 else f"int {arg}"
    fn = f"{helper_ty} *{helper}(void *p) {{ {hbody} }}\n" if rng.random() < .97 else f"int {helper}(void *p) {{ return 0; }}\n"
    src = f"{decl}{statics} {fn}void {NAME}({params}) {{\n{local_decl}{prior}{extra}    {use}\n}}\n"
    if rng.random() < .1:
        src += f"void other({ty} *{arg}) {{ {var} = {helper}({arg}); }}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    if rng.random() < .5:
        return [src, NAME if rng.random() < .96 else "zz", header]
    return [header + src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"constant_pointer_repairs.variants": variants}
