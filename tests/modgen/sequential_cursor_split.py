"""Generators for sequential_cursor_split (tests/module_diff.py): one cursor walked by two or more `if (p) { do { ... p = p->next; } while (p); }` blocks."""


def walk(rng, p):
    head = rng.choice([f"{p} = list;", f"{p} = head->first;", f"{p} = {p}->next;"])
    cond = rng.choice([f"{p}", f"{p} != NULL", f"{p} != 0", f"{p}", f"({p})"] if rng.random() < .93 else [f"{p} == 0"])
    body = rng.choice([f"        use({p});\n        {p} = {p}->next;", f"        {p} = {p}->next + 1;"] if rng.random() < .93 else ["        use(1);", f"        {p} = 0;"])
    loop = rng.choice(["do {", "do{"] if rng.random() < .93 else ["while (1) {"])
    return f"    {head}\n    if ({cond}) {{\n        {loop}\n{body}\n        }} while ({p});\n    }}"


def source(rng, name):
    p = rng.choice(["p", "node"])
    decl = rng.choice([f"    Node *{p};\n", f"    struct Node *{p};\n", f"    int {p};\n", "", f"    Node * {p} ;\n", f"    register Node *{p};\n"])
    walks = "\n".join(walk(rng, p if rng.random() < .93 else "q") + (f"\n    after({p});" if rng.random() < .08 else "") for _ in range(rng.randint(1, 4)))
    extra = f"    int {p}_2;\n" if rng.random() < .15 else ""
    return f"void {name}(Node *list) {{\n{decl}{extra}{walks}\n}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"sequential_cursor_split.variants": args}
