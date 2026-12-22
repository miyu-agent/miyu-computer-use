
LINUX

Roles are named differently here than on Windows: use the ones shown in the rows.
On X11, clicks on listed controls and `set_value` work in the background. Most raw keys, scrolling, dragging and pixel clicks need "delivery_mode": "foreground".
On Wayland it depends on the compositor. Clicks on listed controls usually work in the background, while typing, keys and pixel clicks are often refused. GNOME may need a shell extension to capture windows, and KDE may show a permission dialog that the user has to answer.
Apps list their controls through AT-SPI. Chromium and Electron only do so when started with --force-renderer-accessibility.
