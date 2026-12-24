"""通过 Cargo 的 cdylib 加载 PyO3，避免向解释器或仓库安装二进制文件。"""
from importlib.machinery import ExtensionFileLoader
from importlib.util import module_from_spec, spec_from_loader
from pathlib import Path
import json
import sys

NAME = "mahjong_native"
LIB = Path(__file__).resolve().parent / "native/target/release"
file = LIB / ("libmahjong_native.dylib" if sys.platform == "darwin" else "libmahjong_native.so")
loader = ExtensionFileLoader(NAME, str(file))
native = module_from_spec(spec_from_loader(NAME, loader))
loader.exec_module(native)
SCHEMA, STATE, MAX_ACTIONS, ACTION, INPUT, ROW = native.LAYOUT
if native.LAYOUT != ("wuhan-bc-1", 768, 24, 48, 1920, 1952):
    raise RuntimeError("特征版本不兼容，请重新构建 Rust 扩展")


def dump(path, data):
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n")
    tmp.replace(path)
