#!/usr/bin/env bash
set -euo pipefail
. /etc/os-release
image="dist-linux/SpoolCut-$(cat VERSION)-Linux-x86_64.AppImage"
tail -3 dist-linux/*-Linux-ABI.txt
getconf GNU_LIBC_VERSION
export LIBGL_ALWAYS_SOFTWARE=1

case "$ID" in
    fedora)
        dnf install -y weston mesa-dri-drivers libglvnd-egl libglvnd-glx libglvnd-opengl \
            mesa-libgbm libdrm vulkan-loader libwayland-client libwayland-cursor libwayland-egl \
            dejavu-sans-fonts xkeyboard-config desktop-file-utils python3
        export XDG_RUNTIME_DIR="$(mktemp -d)"
        chmod 700 "$XDG_RUNTIME_DIR"
        export QT_QPA_PLATFORM=wayland WAYLAND_DISPLAY=spoolcut-smoke
        weston --backend=headless --renderer=gl --shell=kiosk-shell.so \
            --socket="$WAYLAND_DISPLAY" --width=1280 --height=900 --idle-time=0 --no-config \
            >"$XDG_RUNTIME_DIR/weston.log" 2>&1 &
        compositor=$!
        trap 'kill "$compositor" 2>/dev/null || true; cat "$XDG_RUNTIME_DIR/weston.log"; rm -rf "$XDG_RUNTIME_DIR"' EXIT
        for attempt in {1..70}; do
            if [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then break; fi
            kill -0 "$compositor"
            sleep 0.1
        done
        test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
        bash packaging/linux/smoke-appimage.sh "$image"
        ;;
    debian|ubuntu)
        apt-get update
        apt-get install -y --no-install-recommends libegl1 libgl1 libopengl0 libgl1-mesa-dri libgbm1 libdrm2 \
            libvulkan1 libwayland-client0 libwayland-cursor0 libwayland-egl1 fonts-dejavu-core \
            xkb-data desktop-file-utils xvfb xauth python3
        QT_QPA_PLATFORM=xcb xvfb-run -a bash packaging/linux/smoke-appimage.sh "$image"
        ;;
    arch)
        pacman -Syu --noconfirm --needed libglvnd mesa libdrm vulkan-icd-loader wayland ttf-dejavu \
            xkeyboard-config desktop-file-utils xorg-server-xvfb xorg-xauth python
        QT_QPA_PLATFORM=xcb xvfb-run -a bash packaging/linux/smoke-appimage.sh "$image"
        ;;
    *)
        exit 1
        ;;
esac
