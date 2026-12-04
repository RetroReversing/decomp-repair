"""PEP 517 build backend wrapping `uv_build` to compile and bundle `libdecomprepair_core`."""
from __future__ import annotations

import base64
import hashlib
import os
import platform
import shutil
import subprocess
import sys
import sysconfig
import zipfile
from pathlib import Path

from uv_build import (  # noqa: F401
    build_sdist,
    get_requires_for_build_editable,
    get_requires_for_build_sdist,
    get_requires_for_build_wheel,
    prepare_metadata_for_build_editable,
    prepare_metadata_for_build_wheel,
)
from uv_build import build_editable as _uv_build_editable
from uv_build import build_wheel as _uv_build_wheel

ROOT = Path(__file__).resolve().parent


def _rust_lib_name() -> str:
    if sys.platform == "darwin":
        return "libdecomprepair_core.dylib"
    if sys.platform == "win32":
        return "decomprepair_core.dll"
    return "libdecomprepair_core.so"


def _build_rust_core() -> bool:
    if os.environ.get("DECOMP_BUILD_RUST", "1").lower() in ("0", "false", "no", "off"):
        return False
    manifest = ROOT / "rust" / "Cargo.toml"
    if not manifest.is_file():
        return False
    cargo = shutil.which("cargo")
    if not cargo:
        return False
    try:
        subprocess.run(
            [cargo, "build", "--offline", "--release", "--lib", "--manifest-path", str(manifest)],
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return False
    lib_name = _rust_lib_name()
    built = manifest.parent / "target" / "release" / lib_name
    if not built.is_file():
        return False
    dest_dir = ROOT / "src" / "decomprepair" / "bin"
    dest_dir.mkdir(parents=True, exist_ok=True)
    dest = dest_dir / lib_name
    tmp = dest_dir / f"{lib_name}.{os.getpid()}.tmp"
    try:
        shutil.copyfile(built, tmp)
        os.replace(tmp, dest)
    finally:
        tmp.unlink(missing_ok=True)
    return True


def _platform_tag() -> str:
    """The wheel platform tag of the machine that built the library, which only loads on its own kind of machine."""
    machine = platform.machine().lower()
    if sys.platform == "darwin":
        # the oldest macOS the compiler targets by default: 11.0 on Apple silicon, 10.12 on Intel
        target = os.environ.get("MACOSX_DEPLOYMENT_TARGET") or ("11.0" if machine == "arm64" else "10.12")
        major, _, minor = target.partition(".")
        return f"macosx_{major}_{minor or 0}_{machine}"
    if sys.platform == "win32":
        return "win_amd64" if machine in ("amd64", "x86_64") else f"win_{machine}"
    return sysconfig.get_platform().replace("-", "_").replace(".", "_")


def _retag(wheel_path: Path, tag: str) -> Path:
    """Rewrite a pure wheel as `py3-none-<tag>`: the file name, the `WHEEL` file's tag and purity, and its `RECORD` entry.

    uv_build makes `py3-none-any` wheels, and an `any` wheel holding a macOS library installs on Linux, where the library
    cannot load. The library is reached through ctypes, so the Python and ABI tags stay `py3` and `none`."""
    name = wheel_path.name
    stem = name[: -len(".whl")]
    head = "-".join(stem.split("-")[:-3])  # distribution-version (and a build tag, if there is one)
    retagged = wheel_path.with_name(f"{head}-py3-none-{tag}.whl")
    with zipfile.ZipFile(wheel_path) as source, zipfile.ZipFile(retagged, "w", zipfile.ZIP_DEFLATED) as target:
        wheel_file = next(n for n in source.namelist() if n.endswith(".dist-info/WHEEL"))
        record_file = next(n for n in source.namelist() if n.endswith(".dist-info/RECORD"))
        lines = []
        for line in source.read(wheel_file).decode().splitlines():
            if line.startswith("Tag:"):
                line = f"Tag: py3-none-{tag}"
            elif line.startswith("Root-Is-Purelib:"):
                line = "Root-Is-Purelib: false"
            lines.append(line)
        wheel_bytes = ("\n".join(lines) + "\n").encode()
        digest = base64.urlsafe_b64encode(hashlib.sha256(wheel_bytes).digest()).rstrip(b"=").decode()
        for info in source.infolist():
            if info.filename == wheel_file:
                target.writestr(info, wheel_bytes)
            elif info.filename == record_file:
                rows = []
                for row in source.read(record_file).decode().splitlines():
                    if row.startswith(wheel_file + ","):
                        row = f"{wheel_file},sha256={digest},{len(wheel_bytes)}"
                    rows.append(row)
                target.writestr(info, "\n".join(rows) + "\n")
            else:
                target.writestr(info, source.read(info.filename))
    wheel_path.unlink()
    return retagged


def build_wheel(wheel_directory: str, config_settings=None, metadata_directory=None) -> str:
    built = _build_rust_core()
    name = _uv_build_wheel(wheel_directory, config_settings=config_settings, metadata_directory=metadata_directory)
    bundled = (ROOT / "src" / "decomprepair" / "bin" / _rust_lib_name()).is_file()
    if built or bundled:
        # a wheel that carries the library is for this platform only
        name = _retag(Path(wheel_directory) / name, _platform_tag()).name
    return name


def build_editable(wheel_directory: str, config_settings=None, metadata_directory=None) -> str:
    _build_rust_core()
    return _uv_build_editable(wheel_directory, config_settings=config_settings, metadata_directory=metadata_directory)
