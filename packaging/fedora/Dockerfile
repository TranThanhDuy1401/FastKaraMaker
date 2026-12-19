FROM fedora:44
RUN dnf install -y gcc gcc-c++ make pkgconf-pkg-config curl \
    alsa-lib-devel fontconfig-devel freetype-devel \
    libxkbcommon-devel libX11-devel wayland-devel mesa-libGL-devel \
    rpm-build \
    && dnf clean all
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH="/root/.cargo/bin:$PATH"
WORKDIR /src
