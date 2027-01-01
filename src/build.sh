#!/usr/bin/env bash
# ============================================================================
# build.sh —— 编译 opluschargeboost.ko（单机或多 KMI）与 Rust 静态主控 bin/opluschargeboost、校验门禁并可选打包
#
#   用法：
#     ./src/build.sh                   # 编译 opluschargeboost.ko 并同步到 dist/opluschargeboost/bin/opluschargeboost.ko (0644)
#     ./src/build.sh --rust            # 跑 cargo test/clippy + 交叉编译静态 bin/opluschargeboost
#     ./src/build.sh --all             # 同时编译 opluschargeboost.ko 与静态 Rust bin/opluschargeboost
#     ./src/build.sh --pack            # 编译 opluschargeboost.ko（并校验 bin/opluschargeboost）后打包 zip
#     ./src/build.sh --all --pack      # 全量编译（Rust + ko）+ 全部门禁 + 打包 zip
#     ./src/build.sh --pack-only       # 仅校验产物门禁（bin/opluschargeboost + ko + 脚本/JS）后打包
#     ./src/build.sh --webui-build     # 使用 pnpm/Vite 构建 React+Arc WebUI 到 dist/opluschargeboost/webroot
#     ./src/build.sh --webui-check     # 校验 WebUI 构建产物、JS 语法与 Vitest 单测
#     ./src/build.sh --release-check   # 仅校验发版前门禁（版本/ABI/versionCode/release-notes）
#     ./src/build.sh mymod.c [--pack]  # 编译同目录其它内核模块 .c（输出 dist/<mod>.ko）
#
#   环境变量：
#     KT=/path/to/kernel_tree          # 编译 opluschargeboost.ko 时必填（或通过 KB 指定上级内核树目录）
#     KB=/path/to/kernel_build_root    # 可选：未设 KT 时默认拼出 $KB/android_kernel_common_...
#     KO_OUT_NAME=6.12-android16-6-4k  # 可选：多 KMI 模式下输出至 dist/opluschargeboost/bin/ko/<name>.ko
#     EXPECTED_TM_SIZE=0x600           # 可选：期望 this_module 节大小（6.6=0x600, 6.12=0x640, 0=仅非零）
#     EXPECTED_INIT_OFF=0x188          # 可选：期望 init_module 在 this_module 中重定位偏移
#     EXPECTED_EXIT_OFF=0x5f8          # 可选：期望 cleanup_module 在 this_module 中重定位偏移
#     EXTRA_SYMVERS=./opluschargeboost.symvers    # 默认自动匹配 <脚本目录>/<模块名>.symvers（若存在）
#     LLVM_BIN=/usr/lib/llvm-18/bin    # 可选覆盖 LLVM 工具链目录
#     PYTHON_ELF=python3               # 可选覆盖含 pyelftools 的 python3 路径
#     RUST_TARGET=aarch64-unknown-linux-musl
#     ZIP_NAME=opluschargeboost-v2.4.0.zip        # 可选覆盖导出 zip 文件名
# ============================================================================
set -eo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$HERE/.." && pwd)"
# 允许通过未入库的 .local/build.env 提供本机内核树与 Python 路径
if [ -f "$REPO_ROOT/.local/build.env" ]; then
    # shellcheck disable=SC1091
    . "$REPO_ROOT/.local/build.env"
fi
: "${KB:=}"
if [ -z "${KT:-}" ] && [ -n "$KB" ]; then
    KT="$KB/android_kernel_common_oneplus_sm8750-oneplus-sm8750_b_16.0.0_oneplus_13"
fi
: "${KT:=}"
: "${OUT:=$REPO_ROOT/dist}"
: "${MODPKG:=$OUT/opluschargeboost}"
: "${RUST_TARGET:=aarch64-unknown-linux-musl}"
: "${KO_OUT_NAME:=}"
: "${EXPECTED_TM_SIZE:=0x600}"
: "${EXPECTED_INIT_OFF:=}"
: "${EXPECTED_EXIT_OFF:=}"

if [ -z "${LLVM_BIN:-}" ]; then
    if [ -d /usr/lib/llvm-18/bin ]; then
        LLVM_BIN=/usr/lib/llvm-18/bin
    else
        LLVM_BIN=""
    fi
fi

: "${PYTHON_ELF:=python3}"

DO_BUILD_KO=1
DO_BUILD_RUST=0
DO_PACK=0
DO_RELEASE_CHECK=0
DO_WEBUI_CHECK=0
DO_WEBUI_BUILD=0
SRC_FILE=""
EXPLICIT_RUST_ONLY=0

for arg in "$@"; do
    case "$arg" in
        --pack) DO_PACK=1 ;;
        --pack-only) DO_BUILD_KO=0; DO_BUILD_RUST=0; DO_PACK=1 ;;
        --release-check) DO_BUILD_KO=0; DO_BUILD_RUST=0; DO_PACK=0; DO_RELEASE_CHECK=1 ;;
        --webui-check) DO_BUILD_KO=0; DO_BUILD_RUST=0; DO_PACK=0; DO_WEBUI_CHECK=1 ;;
        --webui-build) DO_BUILD_KO=0; DO_BUILD_RUST=0; DO_PACK=0; DO_WEBUI_BUILD=1 ;;
        --rust) DO_BUILD_RUST=1; EXPLICIT_RUST_ONLY=1 ;;
        --ko) DO_BUILD_KO=1; EXPLICIT_RUST_ONLY=0 ;;
        --all) DO_BUILD_KO=1; DO_BUILD_RUST=1; EXPLICIT_RUST_ONLY=0 ;;
        -h|--help)
            sed -n '2,27p' "$0"
            exit 0
            ;;
        *.c)
            SRC_FILE="$arg"
            EXPLICIT_RUST_ONLY=0
            ;;
        *)
            echo "未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

if [ "$EXPLICIT_RUST_ONLY" = "1" ] && [ -z "$SRC_FILE" ]; then
    DO_BUILD_KO=0
fi

CARGO_BIN="${CARGO_HOME:-$HOME/.cargo}/bin"
if [ -n "$LLVM_BIN" ]; then
    export PATH="$CARGO_BIN:$LLVM_BIN:$PATH:/usr/sbin:/sbin"
else
    export PATH="$CARGO_BIN:$PATH:/usr/sbin:/sbin"
fi

if [ -n "$SRC_FILE" ]; then
    if [ -f "$SRC_FILE" ]; then
        SRC_PATH="$(cd "$(dirname "$SRC_FILE")" && pwd)/$(basename "$SRC_FILE")"
    elif [ -f "$HERE/$SRC_FILE" ]; then
        SRC_PATH="$HERE/$SRC_FILE"
    elif [ -f "$HERE/$(basename "$SRC_FILE")" ]; then
        SRC_PATH="$HERE/$(basename "$SRC_FILE")"
    else
        echo "找不到源码: $SRC_FILE（已查当前路径及 $HERE）" >&2
        exit 2
    fi
else
    SRC_PATH="$HERE/opluschargeboost.c"
fi
SRC_BASE="$(basename "$SRC_PATH")"
MODNAME="$(basename "$SRC_PATH" .c)"
BUILD="$REPO_ROOT/build/_build_$MODNAME"

verify_ko_elf() {
    local ko_path="$1"
    local exp_tm="${2:-$EXPECTED_TM_SIZE}"
    local exp_init="${3:-$EXPECTED_INIT_OFF}"
    local exp_exit="${4:-$EXPECTED_EXIT_OFF}"
    [ -f "$ko_path" ] || { echo "错误: 找不到内核模块文件: $ko_path" >&2; exit 1; }
    command -v "$PYTHON_ELF" >/dev/null 2>&1 || [ -x "$PYTHON_ELF" ] || {
        echo "错误: 找不到 Python 解释器: $PYTHON_ELF（可通过 PYTHON_ELF 指定）" >&2
        exit 1
    }
    echo "-- 校验 ELF（MODVERSIONS CRC 与 this_module ABI）: $ko_path --"
    "$PYTHON_ELF" - "$ko_path" "$exp_tm" "$exp_init" "$exp_exit" <<'PY'
import struct, sys
from elftools.elf.elffile import ELFFile

ko_path = sys.argv[1]
exp_tm = int(sys.argv[2], 0) if sys.argv[2] else 0
exp_init = int(sys.argv[3], 0) if sys.argv[3] else None
exp_exit = int(sys.argv[4], 0) if sys.argv[4] else None

with open(ko_path, 'rb') as f:
    ef = ELFFile(f)

    syms = []
    ver_sec = ef.get_section_by_name('__versions')
    if ver_sec is not None:
        d = ver_sec.data()
        if len(d) % 64 != 0:
            sys.stderr.write('错误: __versions 节长度非法 (%d B，须为 64 字节整数倍)\n' % len(d))
            sys.exit(1)
        for i in range(len(d) // 64):
            crc = struct.unpack_from('<Q', d, i * 64)[0]
            name = d[i * 64 + 8:i * 64 + 64].split(b'\0')[0].decode('utf-8', errors='replace')
            if name:
                syms.append((name, crc))

    ext_crcs = ef.get_section_by_name('__version_ext_crcs')
    ext_names = ef.get_section_by_name('__version_ext_names')
    if ext_crcs is not None and ext_names is not None:
        cd = ext_crcs.data()
        nd = [x for x in ext_names.data().split(b'\0') if x]
        for idx, nb in enumerate(nd):
            if (idx + 1) * 4 <= len(cd):
                crc = struct.unpack_from('<I', cd, idx * 4)[0]
                syms.append((nb.decode('utf-8', errors='replace'), crc))

    if not syms:
        sys.stderr.write('错误: 缺少 __versions / __version_ext_crcs（MODVERSIONS 未生成）\n')
        sys.exit(1)

    zero_syms = []
    for name, crc in syms:
        print('   crc=%#010x  %s' % (crc, name))
        if crc == 0:
            zero_syms.append(name)
    if zero_syms:
        sys.stderr.write('错误: 存在 0 CRC 符号: %s\n' % ', '.join(zero_syms))
        sys.exit(1)

    tm_sec = ef.get_section_by_name('.gnu.linkonce.this_module')
    if tm_sec is None:
        sys.stderr.write('错误: 缺少 .gnu.linkonce.this_module 节\n')
        sys.exit(1)
    tm_size = tm_sec['sh_size']
    print('   this_module_size=%#x (%06x)' % (tm_size, tm_size))
    if tm_size == 0:
        sys.stderr.write('错误: this_module 大小为 0\n')
        sys.exit(1)
    if exp_tm != 0 and tm_size != exp_tm:
        sys.stderr.write('错误: this_module 大小为 %#x（期望 %#x），可能 insmod 失败\n' % (tm_size, exp_tm))
        sys.exit(1)

    if exp_init is not None or exp_exit is not None:
        rela = ef.get_section_by_name('.rela.gnu.linkonce.this_module')
        symtab = ef.get_section_by_name('.symtab')
        if rela is None or symtab is None:
            sys.stderr.write('错误: 无法校验 init/exit 偏移（缺少 .rela.gnu.linkonce.this_module 或 .symtab）\n')
            sys.exit(1)
        got = {}
        for r in rela.iter_relocations():
            sname = symtab.get_symbol(r['r_info_sym']).name
            if sname in ('init_module', 'cleanup_module'):
                got[sname] = r['r_offset']
        print('   reloc_offsets=%s' % {k: hex(v) for k, v in got.items()})
        if exp_init is not None and got.get('init_module') != exp_init:
            sys.stderr.write('错误: init_module 偏移=%s（期望 %#x）\n' % (got.get('init_module'), exp_init))
            sys.exit(1)
        if exp_exit is not None and got.get('cleanup_module') != exp_exit:
            sys.stderr.write('错误: cleanup_module 偏移=%s（期望 %#x）\n' % (got.get('cleanup_module'), exp_exit))
            sys.exit(1)
PY
}

infer_tm_size_for_kmi() {
    local bn="$1"
    case "$bn" in
        5.15-*.ko|5.15.*) echo "0x3c0" ;;
        5.10-*.ko|5.10.*) echo "0x400" ;;
        6.1-*.ko|6.1.*) echo "0x440" ;;
        6.6-*.ko|6.6.*) echo "0x600" ;;
        6.12-*.ko|6.12.*) echo "0x640" ;;
        6.18-*.ko|6.18.*) echo "0x680" ;;
        *) echo "0" ;;
    esac
}

infer_tm_size_from_ko() {
    local ko_path="$1"
    local vm=""
    if command -v modinfo >/dev/null 2>&1; then
        vm="$(modinfo -F vermagic "$ko_path" 2>/dev/null | awk '{print $1}')"
    fi
    if [ -z "$vm" ] && { command -v "$PYTHON_ELF" >/dev/null 2>&1 || [ -x "$PYTHON_ELF" ]; }; then
        vm="$("$PYTHON_ELF" - "$ko_path" <<'PY' 2>/dev/null || true
import sys
from elftools.elf.elffile import ELFFile
with open(sys.argv[1], 'rb') as f:
    sec = ELFFile(f).get_section_by_name('.modinfo')
    if sec is not None:
        for ent in sec.data().split(b'\0'):
            if ent.startswith(b'vermagic='):
                print(ent[9:].decode('utf-8', errors='replace').split()[0])
                break
PY
)"
    fi
    if [ -n "$vm" ]; then
        infer_tm_size_for_kmi "$vm"
    else
        echo "0"
    fi
}


verify_license_files() {
    local required=(
        "$REPO_ROOT/LICENSE"
        "$REPO_ROOT/LICENSES/GPL-2.0-only.txt"
        "$REPO_ROOT/LICENSES/MPL-2.0.txt"
        "$REPO_ROOT/LICENSES/Arc-UI-MIT.txt"
        "$REPO_ROOT/THIRD_PARTY_NOTICES.md"
        "$REPO_ROOT/webui/THIRD_PARTY_LICENSES.txt"
    )
    local f
    for f in "${required[@]}"; do
        [ -s "$f" ] || { echo "许可门禁失败: 缺少 $f" >&2; exit 1; }
    done
    if [ -e "$REPO_ROOT/LICENSES/MITNC-1.0.txt" ]; then
        echo "许可门禁失败: 仍存在 MITNC-1.0 许可文件" >&2; exit 1
    fi
    if grep -RInE 'SPDX-License-Identifier: LicenseRef-MITNC-1\.0|ported from XiaohaoQvQ/QuickCharge|Adapted from XiaohaoQvQ/QuickCharge' "$REPO_ROOT/src/rust" "$REPO_ROOT/src/opluschargeboost.c" >/dev/null 2>&1; then
        echo "许可门禁失败: 源码仍含 QuickCharge/MITNC 派生声明" >&2; exit 1
    fi
    if [ -e "$REPO_ROOT/src/rust/thermal_rewrite" ] || [ -e "$REPO_ROOT/src/rust/charge_accel.rs" ]; then
        echo "许可门禁失败: 仍存在旧 QuickCharge 派生模块" >&2; exit 1
    fi
    echo "-- 许可门禁 OK (GPL-2.0-only + 第三方声明齐备) --"
}

verify_version_consistency() {
    local cargo_ver sys_ver prop_ver c_abi rust_abi
    cargo_ver="$(awk -F'"' '/^version[[:space:]]*=/{print "v"$2; exit}' "$REPO_ROOT/Cargo.toml" 2>/dev/null | tr -d '\r[:space:]')"
    sys_ver="$(awk -F'"' '/pub const MODULE_VERSION/{print $2; exit}' "$REPO_ROOT/src/rust/sys.rs" 2>/dev/null | tr -d '\r[:space:]')"
    prop_ver="$(awk -F= '$1=="version"{print $2; exit}' "$MODPKG/module.prop" 2>/dev/null | tr -d '\r[:space:]')"
    if [ -z "$cargo_ver" ] || [ -z "$sys_ver" ] || [ -z "$prop_ver" ]; then
        echo "错误: 版本号解析失败 (Cargo.toml=$cargo_ver sys.rs=$sys_ver module.prop=$prop_ver)" >&2
        exit 1
    fi
    if [ "$cargo_ver" != "$sys_ver" ] || [ "$cargo_ver" != "$prop_ver" ]; then
        echo "错误: 版本号不一致! Cargo.toml=$cargo_ver  src/rust/sys.rs=$sys_ver  module.prop=$prop_ver" >&2
        exit 1
    fi
    if [[ ! "$prop_ver" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
        echo "错误: 版本号必须符合 MAJOR.MINOR.PATCH（vX.Y.Z）规则: $prop_ver" >&2
        exit 1
    fi
    c_abi="$(awk '/^#define[[:space:]]+OPLUSCHARGEBOOST_KO_ABI[[:space:]]+/{print $3; exit}' "$REPO_ROOT/src/opluschargeboost.c" 2>/dev/null | tr -d '\r[:space:]')"
    rust_abi="$(awk '/pub const EXPECTED_KO_ABI/{gsub(/;/, "", $NF); print $NF; exit}' "$REPO_ROOT/src/rust/sys.rs" 2>/dev/null | tr -d '\r[:space:]')"
    if [ -z "$c_abi" ] || [ -z "$rust_abi" ] || [ "$c_abi" != "$rust_abi" ]; then
        echo "错误: 内核 ABI 版本不一致! src/opluschargeboost.c OPLUSCHARGEBOOST_KO_ABI=$c_abi  src/rust/sys.rs EXPECTED_KO_ABI=$rust_abi" >&2
        exit 1
    fi
    echo "-- 版本一致性校验 OK: $prop_ver (Cargo.toml == sys.rs == module.prop, KO_ABI=$c_abi) --"
}

verify_release_notes() {
    local prop_ver ver_code notes_file
    verify_version_consistency
    prop_ver="$(awk -F= '$1=="version"{print $2; exit}' "$MODPKG/module.prop" 2>/dev/null | tr -d '\r[:space:]')"
    ver_code="$(awk -F= '$1=="versionCode"{print $2; exit}' "$MODPKG/module.prop" 2>/dev/null | tr -d '\r[:space:]')"
    if [[ ! "$ver_code" =~ ^[0-9]+$ ]] || [ "$ver_code" -le 0 ]; then
        echo "错误: module.prop 中 versionCode 非法: '$ver_code'" >&2
        exit 1
    fi
    notes_file="$REPO_ROOT/release-notes/${prop_ver}.md"
    if [ ! -s "$notes_file" ] || [ -z "$(tr -d '[:space:]' < "$notes_file")" ]; then
        echo "错误: 缺少或为空的发版更新日志: release-notes/${prop_ver}.md" >&2
        echo "提示: 请先补写正文（无需手写 KMI 矩阵与 SHA256，CI 会自动拼接）。" >&2
        exit 1
    fi
    if LC_ALL=C grep -q $'\r' "$notes_file"; then
        echo "错误: release-notes/${prop_ver}.md 含 CRLF 换行，请转为 LF。" >&2
        exit 1
    fi
    echo "-- 发版前校验 OK: $prop_ver (versionCode=$ver_code, release-notes/${prop_ver}.md) --"
}

if [ "$DO_RELEASE_CHECK" = "1" ]; then
    verify_release_notes
    exit 0
fi

verify_rust_bin() {
    local bin_path="$1"
    [ -x "$bin_path" ] || { echo "错误: 找不到可执行 Rust 二进制: $bin_path" >&2; exit 1; }
    echo "-- 校验 Rust 静态二进制 (AArch64 / 无 PT_INTERP): $bin_path --"
    readelf -h "$bin_path" | grep -q 'Machine:.*AArch64' || {
        echo "错误: $bin_path 不是 AArch64 ELF 可执行文件" >&2
        exit 1
    }
    if readelf -l "$bin_path" | grep -q 'INTERP'; then
        echo "错误: $bin_path 包含 PT_INTERP（非纯静态链接）" >&2
        exit 1
    fi
    echo "   AArch64 static OK ($(stat -c%s "$bin_path") B)"
}

verify_rust_arch_invariants() {
    local fail=0
    local pure_files=(
        "$REPO_ROOT/src/rust/control/contract.rs"
        "$REPO_ROOT/src/rust/control/engine.rs"
        "$REPO_ROOT/src/rust/control/pid.rs"
        "$REPO_ROOT/src/rust/control/proto.rs"
        "$REPO_ROOT/src/rust/control/arbiter.rs"
        "$REPO_ROOT/src/rust/control/pacer.rs"
        "$REPO_ROOT/src/rust/control/thermal.rs"
        "$REPO_ROOT/src/rust/control/thresholds.rs"
        "$REPO_ROOT/src/rust/control/oem_plant.rs"
        "$REPO_ROOT/src/rust/uv_unlock/policy.rs"
    )
    local f hits
    for f in "${pure_files[@]}"; do
        [ -f "$f" ] || continue
        hits="$(sed 's|//.*||' "$f" | grep -nE '\b(std::fs|std::thread|std::process|std::env|std::io|SysEnv|SystemTime)\b|Instant::now\b|\b(now_ms|vset|cv_set)[[:space:]]*\(|\b(println|eprintln|print|eprint)!' || true)"
        if [ -n "$hits" ]; then
            echo "架构门禁失败: 纯决策模块 $(basename "$f") 禁止 I/O / 时钟 / SysEnv 依赖:" >&2
            printf '%s\n' "$hits" >&2
            fail=1
        fi
    done

    while IFS= read -r -d '' f; do
        case "$f" in
            */src/rust/tests.rs|*/src/rust/tests/*.rs|*/src/rust/control/sim.rs|*/src/rust/control/replay.rs) continue ;;
        esac
        hits="$(sed 's|//.*||' "$f" | grep -nE 'allow\([^)]*(too_many_arguments|dead_code)' || true)"
        if [ -n "$hits" ]; then
            echo "架构门禁失败: 生产源码 ${f#"$REPO_ROOT"/} 禁止 allow(too_many_arguments/dead_code):" >&2
            printf '%s\n' "$hits" >&2
            fail=1
        fi
    done < <(find "$REPO_ROOT/src/rust" -type f -name '*.rs' -print0)

    if [ "$fail" -ne 0 ]; then
        exit 1
    fi
    echo "-- 架构不变量门禁 OK (纯决策模块 0 I/O, 生产代码 0 allow(too_many_arguments/dead_code)) --"
}

find_pnpm_cmd() {
    if [ -n "${PNPM:-}" ] && [ -x "${PNPM}" ]; then
        echo "${PNPM}"
    elif command -v pnpm >/dev/null 2>&1; then
        echo "pnpm"
    elif command -v corepack >/dev/null 2>&1; then
        echo "corepack pnpm"
    elif command -v npx >/dev/null 2>&1; then
        echo "npx --yes pnpm@10"
    else
        return 1
    fi
}

build_webui() {
    [ -f "$REPO_ROOT/webui/package.json" ] || { echo "错误: 缺少 $REPO_ROOT/webui/package.json" >&2; exit 1; }
    local pnpm_cmd
    pnpm_cmd="$(find_pnpm_cmd)" || { echo "错误: 未找到 pnpm/corepack，无法构建 WebUI" >&2; exit 1; }
    echo "== 构建 React + Arc WebUI =="
    ( cd "$REPO_ROOT/webui" && CI=true $pnpm_cmd install --frozen-lockfile && CI=true $pnpm_cmd run build )
    # Keep generated offline assets diff-clean across macOS/Linux builds.
    for asset in "$MODPKG/webroot/assets/"*; do
        [ -f "$asset" ] && perl -pi -e 's/[ \t]+$//' "$asset"
    done
    verify_webui_invariants
}

verify_webui_invariants() {
    local webroot="$MODPKG/webroot"
    local index_html="$webroot/index.html"

    [ -f "$index_html" ] || { echo "WebUI 门禁失败: 缺少 $index_html（请先运行 ./src/build.sh --webui-build）" >&2; exit 1; }
    if [ -e "$webroot/app.js" ]; then
        echo "WebUI 门禁失败: 检测到旧根目录单体 $webroot/app.js" >&2
        exit 1
    fi
    if [ -d "$webroot/js" ] && find "$webroot/js" -type f -name "*.js" | grep -q .; then
        echo "WebUI 门禁失败: 检测到旧 webroot/js/*.js，Arc WebUI 产物应在 webroot/assets/" >&2
        exit 1
    fi
    # Classic script tags (no type="module", works on file:// and WebViewAssetLoader)
    if grep -qE "<script[^>]+type=[\"']module" "$index_html"; then
        echo "WebUI 门禁失败: index.html 使用了 type=module，file:// WebView 会被 CORS 拦截" >&2
        exit 1
    fi
    local script_refs
    script_refs="$(grep -oE "src=\"\./assets/[^\"]+\.js\"" "$index_html" || true)"
    [ -n "$script_refs" ] || { echo "WebUI 门禁失败: index.html 未引用 ./assets/*.js 脚本" >&2; exit 1; }
    # Offline gate: forbid any external http(s) scripts or stylesheets
    if grep -E "<(script|link)[^>]+(src|href)=\"https?://" "$index_html" | grep -q .; then
        echo "WebUI 门禁失败: index.html 引用了外部网络脚本或样式（必须完全离线打包）:" >&2
        grep -E "<(script|link)[^>]+(src|href)=\"https?://" "$index_html" >&2
        exit 1
    fi

    local ref asset
    while IFS= read -r ref; do
        [ -n "$ref" ] || continue
        asset="${ref#src=\"./}"
        asset="${asset%\"}"
        [ -f "$webroot/$asset" ] || { echo "WebUI 门禁失败: 引用的脚本不存在 $webroot/$asset" >&2; exit 1; }
        if command -v node >/dev/null 2>&1; then
            node -c "$webroot/$asset"
        elif [ "${CI:-}" = "true" ] || [ "$DO_WEBUI_CHECK" = "1" ] || [ "$DO_WEBUI_BUILD" = "1" ]; then
            echo "WebUI 门禁失败: 未找到 node（CI / --webui-check / --webui-build 下禁止静默跳过语法校验）" >&2
            exit 1
        fi
    done <<< "$script_refs"

    local css_refs css_asset
    css_refs="$(grep -oE "href=\"\./assets/[^\"]+\.css\"" "$index_html" || true)"
    [ -n "$css_refs" ] || { echo "WebUI 门禁失败: index.html 未引用本地 CSS 产物" >&2; exit 1; }
    while IFS= read -r ref; do
        [ -n "$ref" ] || continue
        css_asset="${ref#href=\"./}"
        css_asset="${css_asset%\"}"
        [ -f "$webroot/$css_asset" ] || { echo "WebUI 门禁失败: 引用的样式不存在 $webroot/$css_asset" >&2; exit 1; }
    done <<< "$css_refs"

    mkdir -p "$webroot"
    cp -f "$REPO_ROOT/webui/THIRD_PARTY_LICENSES.txt" "$webroot/THIRD_PARTY_LICENSES.txt"
    echo "-- WebUI 构建产物离线门禁 OK ($webroot) --"
}

if [ "$DO_WEBUI_BUILD" = "1" ]; then
    build_webui
    exit 0
fi

if [ "$DO_WEBUI_CHECK" = "1" ]; then
    build_webui
    if [ -f "$REPO_ROOT/webui/package.json" ]; then
        pnpm_cmd="$(find_pnpm_cmd)"
        ( cd "$REPO_ROOT/webui" && CI=true $pnpm_cmd test )
    fi
    exit 0
fi
build_rust_bin() {
    command -v cargo >/dev/null 2>&1 || {
        echo "错误: 未找到 cargo，请先安装 Rust 工具链" >&2
        exit 1
    }
    verify_version_consistency
    verify_rust_arch_invariants
    verify_webui_invariants
    echo "== 构建与测试 Rust 统一主控 (opluschargeboost) =="
    cd "$REPO_ROOT"
    cargo test --locked
    if cargo clippy --version >/dev/null 2>&1; then
        cargo clippy --all-targets -- -D warnings
    fi
    cargo build --release --locked --target "$RUST_TARGET"
    local built="$REPO_ROOT/target/$RUST_TARGET/release/opluschargeboost"
    verify_rust_bin "$built"
    mkdir -p "$MODPKG/bin"
    cp -f "$built" "$MODPKG/bin/opluschargeboost"
    chmod 0755 "$MODPKG/bin/opluschargeboost"
    echo "   dist   : $MODPKG/bin/opluschargeboost ($(stat -c%s "$MODPKG/bin/opluschargeboost") B)"
    md5sum "$MODPKG/bin/opluschargeboost"
}

if [ "$DO_BUILD_RUST" = "1" ]; then
    build_rust_bin
fi

if [ "$DO_BUILD_KO" = "1" ]; then
    [ -n "$KT" ] || { echo "错误: 未指定内核树，请设置环境变量 KT（或 KB）" >&2; exit 2; }
    [ -d "$KT" ] || { echo "找不到内核树: $KT" >&2; exit 2; }
    [ -f "$SRC_PATH" ] || { echo "找不到源码: $SRC_PATH" >&2; exit 2; }
    [ -f "$KT/Module.symvers" ] || { echo "内核树缺 Module.symvers（请先通过 tools/gen_symvers.py 生成）" >&2; exit 2; }
    [ -x "$KT/scripts/mod/modpost" ] || echo "警告: scripts/mod/modpost 未预编译"

    if [ -n "${EXTRA_SYMVERS:-}" ]; then
        if [ "${EXTRA_SYMVERS#/}" = "$EXTRA_SYMVERS" ]; then
            EXTRA_SYMVERS="$(cd "$(dirname "$EXTRA_SYMVERS")" && pwd)/$(basename "$EXTRA_SYMVERS")"
        fi
        [ -f "$EXTRA_SYMVERS" ] || { echo "找不到 EXTRA_SYMVERS: $EXTRA_SYMVERS" >&2; exit 2; }
    elif [ -z "$KO_OUT_NAME" ] && [ -f "$HERE/$MODNAME.symvers" ] && ! grep -q $'\talt_cb_patch_nops\t' "$KT/Module.symvers"; then
        EXTRA_SYMVERS="$HERE/$MODNAME.symvers"
    else
        EXTRA_SYMVERS=""
    fi

    rm -rf "$BUILD"
    mkdir -p "$BUILD" "$OUT"
    cp -f "$SRC_PATH" "$BUILD/$SRC_BASE"
    printf 'obj-m := %s.o\n' "$MODNAME" > "$BUILD/Makefile"

    echo "== 构建 $MODNAME =="
    echo "   内核树 : $KT"
    echo "   输出   : $OUT"
    echo "   源码   : $SRC_PATH -> $BUILD/$SRC_BASE  ($(stat -c%s "$BUILD/$SRC_BASE") B)"

    cd "$KT"
    if [ -n "$EXTRA_SYMVERS" ]; then
        echo "   额外CRC: $EXTRA_SYMVERS"
        LOCALVERSION="" make ARCH=arm64 LLVM=1 M="$BUILD" KBUILD_EXTRA_SYMBOLS="$EXTRA_SYMVERS" modules 2>&1
    else
        LOCALVERSION="" make ARCH=arm64 LLVM=1 M="$BUILD" modules 2>&1
    fi

    KO="$BUILD/$MODNAME.ko"
    [ -f "$KO" ] || { echo "编译未产出 .ko" >&2; exit 1; }

    echo ""
    echo "== 自检 =="
    echo "-- 未定义符号（必须全部在 Module.symvers / EXTRA_SYMVERS 里）--"
    llvm-nm -u "$KO" | sed 's/^/   /'

    verify_ko_elf "$KO" "$EXPECTED_TM_SIZE" "$EXPECTED_INIT_OFF" "$EXPECTED_EXIT_OFF"

    VM="$(modinfo -F vermagic "$KO" 2>/dev/null || modinfo "$KO" | awk '/^vermagic/{print $2}')"
    echo "   vermagic=$VM"

    llvm-strip --strip-debug "$KO"

    if [ -n "$KO_OUT_NAME" ]; then
        mkdir -p "$MODPKG/bin/ko"
        DST_KO="$MODPKG/bin/ko/${KO_OUT_NAME}.ko"
        cp -f "$KO" "$DST_KO"
        chmod 0644 "$DST_KO"
        echo ""
        echo "== 多 KMI 产物 =="
        echo "   $DST_KO  ($(stat -c%s "$DST_KO") B)"
        md5sum "$DST_KO"
    else
        cp -f "$KO" "$OUT/$MODNAME.ko"
        chmod 0644 "$OUT/$MODNAME.ko"
        echo ""
        echo "== 产物 =="
        echo "   $OUT/$MODNAME.ko  ($(stat -c%s "$OUT/$MODNAME.ko") B)"
        md5sum "$OUT/$MODNAME.ko"

        if [ "$MODNAME" = "opluschargeboost" ] && [ -d "$MODPKG/bin" ]; then
            cp -f "$OUT/$MODNAME.ko" "$MODPKG/bin/opluschargeboost.ko"
            chmod 0644 "$MODPKG/bin/opluschargeboost.ko"
            echo "   已同步 -> $MODPKG/bin/opluschargeboost.ko (0644)"
            cmp -s "$OUT/$MODNAME.ko" "$MODPKG/bin/opluschargeboost.ko" || { echo "同步校验失败" >&2; exit 1; }
        fi
    fi
fi

if [ "$DO_PACK" = "1" ]; then
    [ -d "$MODPKG" ] || { echo "找不到模块目录: $MODPKG" >&2; exit 2; }
    [ -x /usr/bin/zip ] || { echo "找不到 /usr/bin/zip" >&2; exit 2; }
    verify_license_files
    verify_version_consistency
    verify_rust_bin "$MODPKG/bin/opluschargeboost"

    KO_VERIFIED=0
    if [ -d "$MODPKG/bin/ko" ]; then
        for kof in "$MODPKG/bin/ko"/*.ko; do
            [ -f "$kof" ] || continue
            bn="$(basename "$kof")"
            exp_tm="$(infer_tm_size_for_kmi "$bn")"
            verify_ko_elf "$kof" "$exp_tm" "" ""
            KO_VERIFIED=$((KO_VERIFIED + 1))
        done
    fi
    if [ -f "$MODPKG/bin/opluschargeboost.ko" ]; then
        exp_tm="$(infer_tm_size_from_ko "$MODPKG/bin/opluschargeboost.ko")"
        verify_ko_elf "$MODPKG/bin/opluschargeboost.ko" "$exp_tm" "" ""
        if [ -f "$OUT/opluschargeboost.ko" ]; then
            cmp -s "$OUT/opluschargeboost.ko" "$MODPKG/bin/opluschargeboost.ko" || { echo "错误: dist/opluschargeboost.ko 与 dist/opluschargeboost/bin/opluschargeboost.ko 不一致，拒绝打包" >&2; exit 1; }
        fi
        KO_VERIFIED=$((KO_VERIFIED + 1))
    fi
    if [ "$KO_VERIFIED" -eq 0 ]; then
        echo "门禁缺失: 既无 dist/opluschargeboost/bin/ko/*.ko 也无 dist/opluschargeboost/bin/opluschargeboost.ko，拒绝打包" >&2
        exit 1
    fi

    if command -v mksh >/dev/null 2>&1; then
        SH_CHECK=mksh
    else
        SH_CHECK=sh
        echo "[WARN] 宿主机未安装 mksh，回退使用 sh -n 进行语法检查；请在实机 Android mksh (/system/bin/sh -n) 复核兼容性！" >&2
    fi
    for shf in \
        "$MODPKG/service.sh" \
        "$MODPKG/post-fs-data.sh" \
        "$MODPKG/uninstall.sh" \
        "$MODPKG/customize.sh" \
        "$MODPKG/bin/webui.sh" \
        "$MODPKG/META-INF/com/google/android/update-binary"; do
        [ -f "$shf" ] || { echo "门禁缺失: $shf 不存在，拒绝打包" >&2; exit 1; }
        "$SH_CHECK" -n "$shf"
    done
    UPD_SCRIPT="$MODPKG/META-INF/com/google/android/updater-script"
    [ -f "$UPD_SCRIPT" ] && grep -qx '#MAGISK' "$UPD_SCRIPT" || {
        echo "门禁缺失: $UPD_SCRIPT 缺失或不含 #MAGISK，拒绝打包" >&2
        exit 1
    }
    verify_webui_invariants
    mkdir -p "$MODPKG/LICENSES" "$MODPKG/webroot"
    cp -f "$REPO_ROOT/LICENSE" "$MODPKG/LICENSE"
    cp -f "$REPO_ROOT/LICENSES/GPL-2.0-only.txt" "$REPO_ROOT/LICENSES/MPL-2.0.txt" "$REPO_ROOT/LICENSES/Arc-UI-MIT.txt" "$MODPKG/LICENSES/"
    cp -f "$REPO_ROOT/THIRD_PARTY_NOTICES.md" "$MODPKG/THIRD_PARTY_NOTICES.md"
    cp -f "$REPO_ROOT/webui/THIRD_PARTY_LICENSES.txt" "$MODPKG/webroot/THIRD_PARTY_LICENSES.txt"
    VER="$(awk -F= '$1=="version"{print $2; exit}' "$MODPKG/module.prop" 2>/dev/null | tr -d '\r[:space:]')"
    [ -n "$VER" ] || { echo "错误: 无法从 module.prop 解析 version" >&2; exit 1; }
    [ -n "${ZIP_NAME:-}" ] || ZIP_NAME="opluschargeboost-${VER}.zip"
    echo ""
    echo "== 打包模块 $ZIP_NAME (ko_count=$KO_VERIFIED) =="
    cd "$MODPKG"
    find "$MODPKG" -name '._*' -o -name '.DS_Store' | xargs -r rm -f
    rm -f "$OUT/$ZIP_NAME"
    /usr/bin/zip -r "$OUT/$ZIP_NAME" . -x 'logs' 'logs/*' '*.bak' '*.swp' '._*' '*/._*' '.DS_Store' '*/.DS_Store' >/dev/null
    echo "   $OUT/$ZIP_NAME  ($(stat -c%s "$OUT/$ZIP_NAME") B)"
    md5sum "$OUT/$ZIP_NAME"
fi
