FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt update && apt install -y --no-install-recommends \
    build-essential pkg-config curl ca-certificates \
    libasound2-dev libfontconfig1-dev libfreetype6-dev \
    libxkbcommon-dev libx11-dev libwayland-dev libgl1-mesa-dev \
    && rm -rf /var/lib/apt/lists/*
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH="/root/.cargo/bin:$PATH"
WORKDIR /src
