"""Generators for pointer_scale_all_repairs: the pointer_scale_repairs inputs, with repeated table reads so two sites fire."""
from . import pointer_scale_repairs as base


def args(rng):
    a = base.args(rng)
    if rng.random() < .6:
        a[0] = a[0].replace("}\n", "    y = *((i * 4) + &D);\n    y = *((j * 4) + &D);\n}\n", 1)
    return a


FUNCTIONS = {"pointer_scale_all_repairs.variants": args}
