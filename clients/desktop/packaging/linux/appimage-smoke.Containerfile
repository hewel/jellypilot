FROM docker.io/library/ubuntu:22.04 AS runtime

# Runtime/display tools only; neither target inherits build dependencies or a
# host GPU/session. Keep Vulkan ICDs out of the common base so recovery exercises
# a genuinely driver-free machine, not a renderer/environment override.
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        dbus-x11 fonts-dejavu-core libegl1 libgl1-mesa-dri libvulkan1 \
        libxkbcommon0 vulkan-tools xauth xdotool xvfb \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --no-create-home --home-dir /tmp/home smoke

COPY clients/desktop/packaging/linux/appimage-smoke.sh /usr/local/libexec/appimage-smoke.sh
USER 1000:1000
WORKDIR /tmp
ENTRYPOINT ["dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 800x600x24 -nolisten tcp", "bash", "/usr/local/libexec/appimage-smoke.sh"]

FROM runtime AS recovery

FROM runtime AS embedded
# Jammy's normally discovered Mesa Vulkan implementation, never a forced ICD,
# adapter, software renderer or backend. The app must report actual Vulkan.
USER root
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends mesa-vulkan-drivers \
    && rm -rf /var/lib/apt/lists/*
USER 1000:1000
