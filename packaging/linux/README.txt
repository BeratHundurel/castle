Castle for Linux x64

This archive contains the Castle desktop app and its optional MCP server.
Extract castle-linux-x64.tar.gz, then run ./castle from the castle directory.
The release tag identifies the version. Executable names stay the same across
updates; sha256sums.txt lists download checksums.

The app stores its database and settings under $XDG_DATA_HOME/castle when
XDG_DATA_HOME is set, or under ~/.local/share/castle otherwise.

The build targets Ubuntu 24.04 and requires WebKitGTK 4.1, GTK 3,
AppIndicator, xdo, ALSA, fontconfig, GLib, libgit2, OpenSSL, VA-API, Vulkan,
Wayland, X11, xkbcommon, SQLite, and zstd runtime libraries. Install the
matching runtime packages for your Linux distribution if they are not already
present.

Reminders use the desktop's freedesktop notification service. Tray behavior
and global shortcuts depend on the desktop environment and are not yet
validated across Wayland and X11 desktops. Castle can add an XDG autostart
entry from Settings when you want it to launch at sign-in.

To register MCP agent access, enable it in Castle's Settings after extracting
the archive. Keep castle-mcp beside castle so Castle can find the helper.
