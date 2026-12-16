# The builder for the desktop app's Linux AppImage (README.md here, "Linux"):
# Ubuntu 22.04 (glibc 2.35), Flutter 3.47.5 (the app's .fvmrc), what
# `flutter build linux` links (GTK 3, libsecret, epoxy), libmpv built here
# from source, and what the AppImage needs (appimagetool 1.9.1 and the
# type2 runtime 20251108; patchelf; ImageMagick for the icon sizes).
# Every download is checked by sha256 (or its git commit).
#
# Why Ubuntu 22.04 and not Debian bookworm like the hub's builder: what the
# AppImage carries from the system must run on glibc 2.35 (Ubuntu 22.04);
# bookworm's libraries need 2.36. The hub library inside still comes from
# the hub's builder (glibc 2.34).
#   docker build -t camstead-app-release-builder:3.47.5 -f linux.Containerfile <an empty folder>
FROM docker.io/library/ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
# libstdc++-12-dev: clang takes the newest GCC it finds (12 here) and
# needs its libstdc++ headers. gcc, nasm, python3-pip (meson), libass, libpulse,
# ALSA, zlib and EGL's headers: for libmpv below.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git unzip xz-utils zip file binutils patchelf \
      clang cmake ninja-build pkg-config make libstdc++-12-dev \
      libgtk-3-dev libsecret-1-dev libepoxy-dev \
      imagemagick desktop-file-utils squashfs-tools \
      gcc g++ nasm python3-pip libass-dev libpulse-dev libasound2-dev zlib1g-dev libegl-dev \
      libayatana-appindicator3-1 \
 && rm -rf /var/lib/apt/lists/*

# libmpv for clips (media_kit), built here into /opt/mpv: the distributions'
# are too old (Ubuntu 22.04 has mpv 0.34, Debian 12 0.35, and with either
# media_kit's software video output stays on a clip's first frame; 0.40
# plays it) and carry FFmpeg's GPL encoders and some hundred libraries. This
# one is LGPL-2.1+ throughout (FFmpeg without --enable-gpl, mpv -Dgpl=false),
# decodes only what clips hold (H.264, H.265, MJPEG; AAC, Opus, MP3, G.711)
# in software, and plays through PulseAudio (PipeWire's too) or ALSA.
# FFmpeg 8.1.3, the newest FFmpeg that mpv 0.41.0 (2025-12) builds with;
# libplacebo 7.387.0 (mpv needs it). Versions and sha256: 2026-10-27.
ARG MESON=1.12.1
ARG FFMPEG=8.1.3
ARG FFMPEG_SHA256=7138d28c96d9d3e3af4ee3d8cad72741f8ffb40da90c1112235dea3ecd3178a3
ARG PLACEBO=7.387.0
ARG PLACEBO_COMMIT=275f7dea27924cdd34ab2e6c20e448b6bc4fab65
ARG MPV=0.41.0
ARG MPV_SHA256=ee21092a5ee427353392360929dc64645c54479aefdb5babc5cfbb5fad626209
RUN pip3 install --no-cache-dir "meson==${MESON}" \
 && mkdir -p /tmp/b /opt/mpv/share/licenses && cd /tmp/b \
 && curl -fsSL -o ffmpeg.tar.xz "https://ffmpeg.org/releases/ffmpeg-${FFMPEG}.tar.xz" \
 && echo "${FFMPEG_SHA256}  ffmpeg.tar.xz" | sha256sum -c - \
 && tar -xJf ffmpeg.tar.xz \
 && cd "ffmpeg-${FFMPEG}" \
 && ./configure --prefix=/opt/mpv --libdir=/opt/mpv/lib --enable-shared --disable-static --enable-pic \
      --disable-programs --disable-doc --disable-debug --disable-autodetect --enable-zlib \
      --disable-everything --disable-avdevice \
      --enable-decoder=h264,hevc,mjpeg,aac,aac_latm,opus,mp3float,pcm_alaw,pcm_mulaw,pcm_s16le \
      --enable-demuxer=mov,matroska,mpegts,mp3,aac,wav,h264,hevc,mjpeg \
      --enable-parser=h264,hevc,mjpeg,aac,aac_latm,opus,mpegaudio \
      --enable-protocol=file,pipe,fd \
      --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,null \
      --enable-filter=abuffer,abuffersink,buffer,buffersink,aformat,anull,aresample,atrim,asetpts,volume,format,null,scale,trim,setpts \
 && make -j"$(nproc)" > /dev/null && make install > /dev/null \
 && cp COPYING.LGPLv2.1 /opt/mpv/share/licenses/ffmpeg-COPYING.LGPLv2.1 \
 && cd /tmp/b \
 && git clone -q --depth 1 --branch "v${PLACEBO}" --recurse-submodules --shallow-submodules \
      https://github.com/haasn/libplacebo.git \
 && [ "$(git -C libplacebo rev-parse HEAD)" = "${PLACEBO_COMMIT}" ] \
 && meson setup libplacebo/build libplacebo --prefix=/opt/mpv --libdir=lib --buildtype=release \
      -Dvulkan=disabled -Dopengl=enabled -Dd3d11=disabled -Dglslang=disabled -Dshaderc=disabled \
      -Dlcms=disabled -Ddovi=disabled -Dlibdovi=disabled -Dunwind=disabled -Dxxhash=disabled \
      -Ddemos=false -Dtests=false > /dev/null \
 && ninja -C libplacebo/build install > /dev/null \
 && cp libplacebo/LICENSE /opt/mpv/share/licenses/libplacebo-LICENSE \
 && curl -fsSL -o mpv.tar.gz "https://github.com/mpv-player/mpv/archive/refs/tags/v${MPV}.tar.gz" \
 && echo "${MPV_SHA256}  mpv.tar.gz" | sha256sum -c - \
 && tar -xzf mpv.tar.gz \
 && PKG_CONFIG_PATH=/opt/mpv/lib/pkgconfig meson setup "mpv-${MPV}/build" "mpv-${MPV}" \
      --prefix=/opt/mpv --libdir=lib --buildtype=release --auto-features=disabled \
      -Dlibmpv=true -Dcplayer=false -Dgpl=false -Dgl=enabled -Dplain-gl=enabled -Degl=enabled \
      -Dpulse=enabled -Dalsa=enabled -Dlibavdevice=disabled \
 && ninja -C "mpv-${MPV}/build" install > /dev/null \
 && cp "mpv-${MPV}/LICENSE.LGPL" /opt/mpv/share/licenses/mpv-LICENSE.LGPL \
 && printf '%s\n' \
      "FFmpeg ${FFMPEG}: https://ffmpeg.org/releases/ffmpeg-${FFMPEG}.tar.xz (sha256 ${FFMPEG_SHA256})" \
      "libplacebo ${PLACEBO}: https://github.com/haasn/libplacebo, tag v${PLACEBO} (commit ${PLACEBO_COMMIT})" \
      "mpv ${MPV}: https://github.com/mpv-player/mpv/archive/refs/tags/v${MPV}.tar.gz (sha256 ${MPV_SHA256})" \
      "Built by app/release/linux.Containerfile (its configure and meson options) in the Camstead repository." \
      > /opt/mpv/share/licenses/SOURCES.txt \
 && echo /opt/mpv/lib > /etc/ld.so.conf.d/camstead-mpv.conf && ldconfig \
 && cd / && rm -rf /tmp/b
ENV PKG_CONFIG_PATH=/opt/mpv/lib/pkgconfig

# releases_linux.json (storage.googleapis.com/flutter_infra_release), 2026-10-27.
ARG FLUTTER=3.47.5
ARG FLUTTER_SHA256=2132e990f236f8d22e7c6314b29a191a95b10d7cbcfec9b4e2e303d996652cbb
RUN curl -fsSL -o /tmp/flutter.tar.xz \
      "https://storage.googleapis.com/flutter_infra_release/releases/stable/linux/flutter_linux_${FLUTTER}-stable.tar.xz" \
 && echo "${FLUTTER_SHA256}  /tmp/flutter.tar.xz" | sha256sum -c - \
 && tar -xJf /tmp/flutter.tar.xz -C /opt \
 && rm /tmp/flutter.tar.xz \
 && git config --global --add safe.directory '*'
ENV PATH=/opt/flutter/bin:$PATH FLUTTER_SUPPRESS_ANALYTICS=true PUB_CACHE=/pub-cache
RUN flutter --version && flutter precache --linux --no-android --no-ios

# GitHub's sha256 for each asset, 2026-10-27 (appimagetool's own runtime
# download is skipped with --runtime-file). It is unpacked with unsquashfs
# from the end of its ELF part, never run as an AppImage: a host with an
# AppImage binfmt handler (NixOS's appimage-run) would hand it to a program
# the container doesn't have ("not found").
ARG APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
ARG RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
RUN curl -fsSL -o /opt/appimagetool.AppImage \
      https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
 && curl -fsSL -o /opt/runtime-x86_64 \
      https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
 && echo "${APPIMAGETOOL_SHA256}  /opt/appimagetool.AppImage" | sha256sum -c - \
 && echo "${RUNTIME_SHA256}  /opt/runtime-x86_64" | sha256sum -c - \
 && off=$(readelf -h /opt/appimagetool.AppImage | awk '/Start of section headers/{s=$5} /Size of section headers/{z=$5} /Number of section headers/{n=$5} END{print s+z*n}') \
 && unsquashfs -q -n -o "$off" -d /opt/appimagetool /opt/appimagetool.AppImage \
 && rm /opt/appimagetool.AppImage && /opt/appimagetool/AppRun --version
ENV APPIMAGETOOL=/opt/appimagetool/AppRun APPIMAGE_RUNTIME=/opt/runtime-x86_64
