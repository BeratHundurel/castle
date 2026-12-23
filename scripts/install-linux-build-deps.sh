#!/usr/bin/env bash
set -euo pipefail

sudo apt-get update
sudo apt-get install --yes \
  build-essential \
  clang \
  pkg-config \
  libappindicator3-dev \
  libasound2-dev \
  libfontconfig-dev \
  libgit2-dev \
  libglib2.0-dev \
  libgtk-3-dev \
  libsqlite3-dev \
  libssl-dev \
  libva-dev \
  libvulkan1 \
  libwayland-dev \
  libwebkit2gtk-4.1-dev \
  libx11-xcb-dev \
  libxdo-dev \
  libxkbcommon-dev \
  libxkbcommon-x11-dev \
  libzstd-dev \
  vulkan-validationlayers
