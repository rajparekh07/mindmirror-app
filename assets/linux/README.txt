mindmirror for Linux (beta)

Nobody has tried it yet with a real graphics card, a touchpad, typing that needs an input method
(Hindi, Chinese, Japanese) or an agent that's signed in. If something doesn't work, please say so,
with your distribution and desktop:
https://github.com/rajparekhinc/mindmirror-app/issues

To try it, open bin/mindmirror.

To add it to your apps menu, run ./install.sh in a terminal. It installs for you only, in
~/.local, and needs no password. ./install.sh --remove takes it out again. Your notes stay.

It needs a 64-bit Intel or AMD computer and a distribution with glibc 2.31 or later (most since
2020).
Most desktops have the rest of what it uses. If the window doesn't open, install these:

  Fedora:    sudo dnf install libxkbcommon-x11 mesa-vulkan-drivers xdg-desktop-portal
  Arch:      sudo pacman -S libxkbcommon-x11 vulkan-icd-loader xdg-desktop-portal
  openSUSE:  sudo zypper install libxkbcommon-x11-0 libvulkan1 xdg-desktop-portal
  Debian and Ubuntu: use the .deb instead, which brings them along.

Notes go in ~/mindmirror. Claude Code, Codex and Grok Build need Node.js.

mindmirror is free software under the MIT licence (LICENSE). The licences of everything else in
it are in share/mindmirror/Licences.txt.
