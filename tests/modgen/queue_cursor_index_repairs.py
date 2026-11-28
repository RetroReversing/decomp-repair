"""Generators for queue_cursor_index_repairs (tests/module_diff.py): m2c cursors (`*p++ = x; count++;`, `*q`, `q++; i++;`) over a stack queue."""


def args(rng):
    arr = rng.choice(["sp10", "queue", "buf"])
    w, r_ = rng.choice([("p", "q"), ("var_s2", "var_s5")]), None
    w, r_ = w
    cnt = rng.choice(["count", "n"])
    i = rng.choice(["i", "var_s3"])
    init_w = rng.choice([f"    {w} = {arr};\n", f"    {w} = &{arr}[{cnt}];\n", f"    {w} = &{arr}[0];\n", f"    {w} = &{arr}[k];\n"])
    init_c = rng.choice([f"    {cnt} = 0;\n", f"    {cnt} = 0;\n", f"    {cnt} = 1;\n", f"    {cnt}++;\n    {cnt} = 0;\n", ""])
    init_r = rng.choice([f"    {r_} = {arr};\n", f"    {r_} = &{arr}[{i}];\n"])
    init_i = rng.choice([f"    {i} = 0;\n", f"    {i} = 0;\n", ""])
    store = rng.choice([f"*{w}++ = node;\n        {cnt}++;", f"*{w}++ = node + 1;\n        ++{cnt};", f"*{w}++ = node;\n        {cnt} += 1;", f"*{w}++ = node;\n        foo();\n        {cnt}++;",
                        f"*{w}++ = a;\n        other++;", f"*{w} = node;"])
    read = rng.choice([f"item = *{r_};", f"item = *{r_} + 1;", f"item = *{r_}++;", f"item = x**{r_};", f"item = ({r_})->f;", f"item = {r_}[0];", f"foo({r_});", f"item = *{r_};"])
    step = rng.choice([f"{i}++;\n        {r_}++;", f"{r_}++;\n        {i}++;", f"{i}++;", f"{r_} += 1;\n        {i} += 1;", f"{r_}++;"])
    wh = rng.choice([f"{i} < {cnt}", "more", "1"])
    decl = rng.choice([f"    s32 *{w};\n    s32 *{r_};\n", f"    s32 *{w}, *{r_}, z;\n", f"    s32 *{w};\n    s32 {r_};\n"])
    src = (f"void f(struct N *node) {{\n    s32 {arr}[16];\n    s32 {cnt};\n    s32 {i};\n    s32 k;\n    s32 item;\n    s32 other;\n    s32 a;\n{decl}"
           f"{init_c}{init_i}{init_w}{init_r}    do {{\n        {read}\n        {store}\n        {step}\n    }} while ({wh});\n}}\n")
    if rng.random() < .05:
        src = src.replace("    do {", "    goto x;\n    do {", 1)
    if rng.random() < .15:
        src += "void g(void) { s32 q[4]; }\n"
    return [src, rng.choice(["f"] * 15 + ["nope"]), ""]


FUNCTIONS = {"queue_cursor_index_repairs.variants": args}
