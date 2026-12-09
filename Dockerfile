FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt update && apt install -y --no-install-recommends \
    python3 python3-venv libpython3.10 binutils ca-certificates \
    libglib2.0-0 libdbus-1-3 libxkbcommon0 libxkbcommon-x11-0 libpulse0 libva2 libva-drm2 \
    libgl1 libegl1 libopengl0 libasound2 libfontconfig1 libfreetype6 libx11-6 \
    libxcb-cursor0 libxcb-icccm4 libxcb-image0 libxcb-keysyms1 libxcb-render-util0 \
    libxcb-shape0 libxcb-xkb1 libxi6 libxrender1 \
    && rm -rf /var/lib/apt/lists/*
RUN apt update && apt install -y --no-install-recommends \
    libxrandr2 libxcomposite1 libxdamage1 \
    && rm -rf /var/lib/apt/lists/*
RUN python3 -m venv /opt/venv
COPY requirements.txt requirements-build.txt /tmp/
RUN /opt/venv/bin/pip install --no-cache-dir -r /tmp/requirements-build.txt
ENV PATH="/opt/venv/bin:$PATH"
WORKDIR /src
