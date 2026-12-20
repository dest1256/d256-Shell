#!/usr/bin/env bash
# Run INSIDE the dev container. Makes Chromium use Noto Sans / JetBrains Mono (same as the Rust fallback fonts).
# Packages (once, as root, from the host):  docker exec -u root devcontainer-dev-1 apt-get install -y --no-install-recommends fonts-noto-core fonts-jetbrains-mono
mkdir -p ~/.config/fontconfig
cat > ~/.config/fontconfig/fonts.conf <<'XML'
<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig>
 <match target="pattern"><test name="family"><string>sans-serif</string></test><edit name="family" mode="assign" binding="strong"><string>Noto Sans</string></edit></match>
 <match target="pattern"><test name="family"><string>system-ui</string></test><edit name="family" mode="assign" binding="strong"><string>Noto Sans</string></edit></match>
 <match target="pattern"><test name="family"><string>Segoe UI</string></test><edit name="family" mode="assign" binding="strong"><string>Noto Sans</string></edit></match>
 <match target="pattern"><test name="family"><string>Segoe UI Variable</string></test><edit name="family" mode="assign" binding="strong"><string>Noto Sans</string></edit></match>
 <match target="pattern"><test name="family"><string>Segoe UI Variable Text</string></test><edit name="family" mode="assign" binding="strong"><string>Noto Sans</string></edit></match>
 <match target="pattern"><test name="family"><string>monospace</string></test><edit name="family" mode="assign" binding="strong"><string>JetBrains Mono</string></edit></match>
 <match target="pattern"><test name="family"><string>Cascadia Mono</string></test><edit name="family" mode="assign" binding="strong"><string>JetBrains Mono</string></edit></match>
 <match target="pattern"><test name="family"><string>Cascadia Code</string></test><edit name="family" mode="assign" binding="strong"><string>JetBrains Mono</string></edit></match>
 <match target="pattern"><test name="family"><string>Consolas</string></test><edit name="family" mode="assign" binding="strong"><string>JetBrains Mono</string></edit></match>
</fontconfig>
XML
fc-cache -f
for f in sans-serif system-ui "Segoe UI" monospace "Cascadia Mono" Consolas; do echo "$f -> $(fc-match "$f")"; done
