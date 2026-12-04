"""A wheel that carries the Rust library is retagged for the platform that built it (`_build_backend._retag`)."""
import base64
import hashlib
import importlib
import sys
import zipfile
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent


def backend():
    pytest.importorskip("uv_build")
    sys.path.insert(0, str(ROOT))
    try:
        return importlib.import_module("_build_backend")
    finally:
        sys.path.remove(str(ROOT))


def record_row(name, data):
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    return f"{name},sha256={digest},{len(data)}"


def pure_wheel(folder):
    path = folder / "decomprepair-1.2.3-py3-none-any.whl"
    wheel = b"Wheel-Version: 1.0\nGenerator: uv\nRoot-Is-Purelib: true\nTag: py3-none-any\n"
    body = b"print('hi')\n"
    record = "\n".join([
        record_row("decomprepair/__init__.py", body),
        record_row("decomprepair-1.2.3.dist-info/WHEEL", wheel),
        "decomprepair-1.2.3.dist-info/RECORD,,",
    ]) + "\n"
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("decomprepair/__init__.py", body)
        z.writestr("decomprepair-1.2.3.dist-info/WHEEL", wheel)
        z.writestr("decomprepair-1.2.3.dist-info/RECORD", record)
    return path


def test_retag_renames_marks_platform_and_keeps_record_true(tmp_path):
    module = backend()
    out = module._retag(pure_wheel(tmp_path), "macosx_11_0_arm64")
    assert out.name == "decomprepair-1.2.3-py3-none-macosx_11_0_arm64.whl"
    assert [p.name for p in tmp_path.glob("*.whl")] == [out.name]  # the `any` wheel is gone
    with zipfile.ZipFile(out) as z:
        assert z.testzip() is None
        wheel = z.read("decomprepair-1.2.3.dist-info/WHEEL").decode()
        assert "Tag: py3-none-macosx_11_0_arm64" in wheel and "Root-Is-Purelib: false" in wheel
        for row in z.read("decomprepair-1.2.3.dist-info/RECORD").decode().splitlines():
            name, digest, size = row.split(",")
            if digest:  # RECORD does not list itself
                assert row == record_row(name, z.read(name))


def test_platform_tag_names_this_machine():
    tag = backend()._platform_tag()
    assert tag and "-" not in tag and "." not in tag
