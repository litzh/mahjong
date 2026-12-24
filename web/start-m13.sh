#!/bin/sh
set -eu
export MAHJONG_M13_ROOT="${MAHJONG_M13_ROOT:-/Volumes/MC200Pro/mahjong/m13-01}"
export MAHJONG_PORT="${MAHJONG_PORT:-8788}"
export MAHJONG_DATA="${MAHJONG_DATA:-$(dirname "$MAHJONG_M13_ROOT")/play-m13a}"
# 与训练时使用相同的缓存命名空间，推理进程使用 uv --offline。
export UV_DEFAULT_INDEX="${UV_DEFAULT_INDEX:-https://pypi.tuna.tsinghua.edu.cn/simple}"
if [ ! -r "$MAHJONG_M13_ROOT/pure/model.pt" ]; then
    echo "未找到 M13-A 权重，请确认 MC200Pro 已挂载" >&2
    exit 1
fi
cargo build --locked --release --manifest-path training/native/Cargo.toml
cargo build --locked --release --features web --bin mahjong-web
exec target/release/mahjong-web
