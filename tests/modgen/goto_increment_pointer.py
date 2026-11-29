"""Generators for goto_increment_pointer.variants: a KMC-style state handler whose arms increment one slot through a pointer into an extern table
(`p = (i * 4) + tab; *p = *p + 1; goto next;`) beside a shared `store: *p = t; next:` label, with the perturbations each guard looks for."""

NAMES = ["f", "func_80006000", "handler"]
PERTURB = [None] * 12 + [
    "no_extern", "dup_label", "temp_read", "temp_addr", "ptr_addr", "bad_s32", "define_macro", "include", "cpp", "second_form",
    "second_form_bad", "nested_ptr", "shadow", "multi", "backward", "missing", "omitted", "bad_flag", "ok_flag", "volatile", "no_store",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    s32 = "typedef signed int s32;\n"
    if p == "bad_s32":
        s32 = "typedef unsigned int s32;\n"
    elif p == "define_macro":
        s32 += "#define tab2 3\n#define t tmp2\n"
    elif p == "include":
        s32 = "#include <stdio.h>\n" + s32
    elif p == "cpp":
        s32 += "class C {};\n"
    table = "tab"
    ext = "" if p == "no_extern" else f"extern char {table}[];\n"
    ptr, temp, label, nxt = "p", "t", "store", "done"
    if p == "dup_label":
        label = nxt
    decl_ptr = f"    s32 *{ptr};\n"
    decl_temp = f"    s32 {temp};\n"
    if p == "volatile":
        decl_temp = f"    volatile s32 {temp};\n"
    if p == "nested_ptr":
        decl_ptr = f"    {{ s32 *{ptr}; }}\n"
    extra = ""
    if p == "shadow":
        extra = f"    {{ int {temp}; use({temp}); }}\n"
    elif p == "multi":
        extra = f"    {{ int other, {temp}; use({temp}); }}\n"
    elif p == "temp_read":
        extra = f"    use({temp});\n"
    elif p == "temp_addr":
        extra = f"    take(&{temp});\n"
    elif p == "ptr_addr":
        extra = f"    take(&{ptr});\n"
    arms = []
    for k in range(rng.randint(1, 3)):
        idx = rng.choice(["i", "n", "state"])
        arms.append(f"    if (n == {k}) {{\n        {ptr} = ({idx} * 4) + {table};\n        *{ptr} = *{ptr} + 1;\n        goto {nxt};\n    }}\n")
    if p in ("second_form", "second_form_bad"):
        arms.append(f"    if (n == 9) {{\n        {{ __typeof__({'tab' if p == 'second_form' else ptr} + 0) b; b = {'tab' if p == 'second_form' else ptr}; {ptr} = b + (i * 4); }}\n"
                    f"        {temp} = *{ptr} + 1;\n        goto {label};\n    }}\n")
    other = f"    {temp} = n + 1;\n    {ptr} = a;\n    goto {label};\n" if rng.random() < .8 else f"    {temp} = n;\n"
    store = f"{label}: *{ptr} = {temp};\n{nxt}:\n" if p != "no_store" else f"{label}: *{ptr} = {temp} + 1;\n{nxt}:\n"
    if p == "backward":
        store += f"    if (n > 5) {{\n        goto {label};\n    }}\n"
    tail = "    return 0;\n"
    return (f"{s32}{ext}s32 {name}(s32 *a, s32 n, s32 i, s32 state) {{\n{decl_ptr}{decl_temp}{extra}"
            + "".join(arms) + other + store + tail + "}\n")


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    src = source(rng, name, p)
    if p == "omitted":
        return [src, name]
    header = rng.choice(["", "", "extern char tab[];\n", "#define foo 1\n"])
    flags = None
    if p == "bad_flag":
        flags = rng.choice([["-DX=1"], ["-O2", "-include", "x.h"], ["@args"]])
    elif p == "ok_flag" or rng.random() < .3:
        flags = rng.choice([[], ["-O2", "-G0"], ["-mips3"]])
    return [src, name, header, flags]


FUNCTIONS = {"goto_increment_pointer.variants": args}
