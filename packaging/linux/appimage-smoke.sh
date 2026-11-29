#!/usr/bin/env bash
# One ordinary first launch on private Xvfb in a network-disabled Jammy container.
# Both container targets use this gate; the argument selects assertions only.
set -euo pipefail
shopt -s nullglob
[[ $(id -u) == 1000 ]]
[[ $# == 1 && ($1 == embedded || $1 == recovery) ]]
scenario=$1
image=/input/JellyPilot.AppImage
sha256sum "$image"
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/runtime LANG=C.UTF-8
mkdir -m 0700 "$HOME" "$XDG_RUNTIME_DIR"
log=/tmp/startup.log
driver_log=/tmp/vulkaninfo.log
launcher=

cleanup() {
  status=$?
  trap - EXIT
  echo "=== Ubuntu 22.04 $scenario Vulkan availability ==="
  cat "$driver_log" 2>/dev/null || true
  echo "=== Ubuntu 22.04 $scenario AppImage stdout/stderr ==="
  cat "$log" 2>/dev/null || true
  if [[ -n $launcher ]]; then
    kill "$launcher" 2>/dev/null || true
  fi
  exit "$status"
}
trap cleanup EXIT

fail() {
  echo "Ubuntu 22.04 $scenario startup: $*" >&2
  exit 1
}

# Fail rather than silently inheriting a rendering/player override. The only app
# environment opt-in below captures diagnostics; it must not change startup.
for variable in WGPU_BACKEND WGPU_ADAPTER_NAME WGPU_POWER_PREF \
  VK_ICD_FILENAMES VK_DRIVER_FILES VK_ADD_DRIVER_FILES VK_LOADER_DRIVERS_SELECT \
  VK_LOADER_DRIVERS_DISABLE LIBGL_ALWAYS_SOFTWARE MESA_LOADER_DRIVER_OVERRIDE \
  GALLIUM_DRIVER JELLYPILOT_LIBMPV JELLYPILOT_MPV_BASELINE JELLYPILOT_MPV_HOST_ABI; do
  [[ ! -v $variable ]] || fail "unexpected override $variable"
done

if vulkaninfo --summary >"$driver_log" 2>&1; then
  [[ $scenario == embedded ]] || fail 'driver-free target unexpectedly has usable Vulkan'
else
  [[ $scenario == recovery ]] || fail 'embedded target has no usable Vulkan'
fi
if [[ $scenario == recovery ]]; then
  icds=(/etc/vulkan/icd.d/*.json /usr/share/vulkan/icd.d/*.json /usr/local/share/vulkan/icd.d/*.json)
  [[ ${#icds[@]} == 0 && ! -e /dev/dri ]] || fail 'recovery target contains a Vulkan ICD or GPU device'
fi
title='^JellyPilot$'

# Only AppImage transport changes because containers have no FUSE. No app flags,
# saved settings, rendering override or backend override: match the catalog run.
: >"$log"
APPIMAGE_EXTRACT_AND_RUN=1 JELLYPILOT_STARTUP_CAPTURE=1 "$image" > >(tee "$log") 2>&1 &
launcher=$!

stage() {
  grep -Fxq "JELLYPILOT_STARTUP_STAGE $1" "$log"
}

owned_window() {
  local window=$1 pid=$2 ancestor=$2 parent
  [[ $pid =~ ^[0-9]+$ ]] || return 1
  [[ $(readlink "/proc/$pid/exe") == */usr/bin/jellypilot ]] || return 1
  [[ $(awk '$1 == "Uid:" {print $2}' "/proc/$pid/status") == "$(id -u)" ]] || return 1
  # AppImage extraction may retain a parent runtime process. The mapped window
  # must belong to this launch, not merely a process with a matching executable.
  while [[ $ancestor != "$launcher" ]]; do
    [[ $ancestor -gt 1 ]] || return 1
    parent=$(awk '$1 == "PPid:" {print $2}' "/proc/$ancestor/status") || return 1
    [[ $parent =~ ^[0-9]+$ ]] || return 1
    ancestor=$parent
  done
  [[ $(xdotool getwindowpid "$window" 2>/dev/null) == "$pid" ]] || return 1
  xdotool search --onlyvisible --name "$title" 2>/dev/null | grep -Fxq "$window"
}

ready() {
  stage backend-embedded || return 1
  if [[ $scenario == embedded ]]; then
    stage embedded-host-exit && stage compositor-init-exit && stage window-opened \
      && grep -Eq '^JELLYPILOT_RENDERER .* actual=vulkan$' "$log"
  else
    stage embedded-assets-exit && stage gpu-instance-enter && stage backend-recovery \
      && stage window-opened && grep -Eq '^JELLYPILOT_RENDERER .* actual=software$' "$log"
  fi
}

reject_fallback() {
  stage backend-external && fail 'silently selected External MPV'
  if [[ $scenario == embedded ]]; then
    if stage backend-recovery \
      || { grep '^JELLYPILOT_RENDERER ' "$log" | grep -Evq ' actual=(vulkan|pending)$'; }; then
      fail 'initialized recovery/non-Vulkan rendering instead of the embedded main shell'
    fi
  else
    if stage embedded-host-exit \
      || { grep '^JELLYPILOT_RENDERER ' "$log" | grep -Evq ' actual=(software|pending)$'; }; then
      fail 'driver-free launch unexpectedly initialized a Vulkan renderer/embedded host'
    fi
  fi
  return 0
}

deadline=$((SECONDS + 30))
while ((SECONDS < deadline)); do
  kill -0 "$launcher" 2>/dev/null || fail 'AppImage exited before readiness'
  for window in $(xdotool search --onlyvisible --name "$title" 2>/dev/null || true); do
    pid=$(xdotool getwindowpid "$window" 2>/dev/null) || continue
    owned_window "$window" "$pid" && ready || continue
    ((SECONDS < deadline)) || fail 'main shell became ready after the 30-second deadline'
    # Both lanes must show the real login/browse shell, never an error dialog.
    # Retain the same mapped window, owner and lane evidence for eight seconds.
    for ((stable=0; stable<8; stable++)); do
      sleep 1
      kill -0 "$launcher" "$pid" 2>/dev/null || fail 'AppImage/window owner exited after readiness'
      owned_window "$window" "$pid" || fail 'ready window disappeared or changed owner'
      ready || fail 'ready window lost its mode evidence'
      reject_fallback
    done
    echo "Offline Ubuntu 22.04 $scenario startup passed: window=$window pid=$pid uid=$(id -u), stable for 8 seconds"
    exit 0
  done
  sleep 1
done
fail 'no matching mapped, owned, ready main window within 30 seconds'
