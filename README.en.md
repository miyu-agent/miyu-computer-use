# Computer use (computer-use)

[简体中文](README.md) | English

An extension package for Miyu that lets the AI operate desktop apps on Windows, macOS and Linux: read the controls in a window, click, type, press keys, take screenshots and launch apps. It works in the background where it can, without using your mouse and keyboard.

```sh
miyu pkg install computer-use
miyu computer-use        # shows which method is in use and whether it is ready
```

Once it is installed, tell the AI what you want, for example "write a note in Notepad and save it to the desktop".

## Systems

| System | Method | Extra installation |
|---|---|---|
| Windows 10 and 11 | [Cua Driver](https://github.com/trycua/cua), included in the package | None |
| Linux (X11, Wayland) | Cua Driver, included in the package | None |
| [shorinniri](https://github.com/SHORiN-KiWATA/niri) | The desktop's own `niri msg agent`; Cua Driver is not started | None |
| macOS | The official Cua Driver app | Required, see below |

shorinniri is a fork of niri, and only the fork provides `niri msg agent`. The official niri is treated as an ordinary Wayland desktop.

### macOS

macOS grants the Accessibility and Screen Recording permissions only to signed apps, so the package does not include Cua Driver and you have to install it yourself. If it is missing, `miyu computer-use` prints the two commands to run. One of them turns off Cua Driver's telemetry. Afterwards, allow CuaDriver under both permissions in System Settings.

The macOS part has not been tested on a real Mac.

## Limits

- Some actions are not possible in the background, such as pressing keys, scrolling or choosing from a drop-down list in a browser window on Windows. The AI then has to bring the window to the front, and asks you first.
- An app may bring itself to the front when it starts. The AI cannot see that.
- On Wayland, typing and key presses in the background are often refused. How much works depends on the desktop.
- Programs running as administrator, the lock screen and Windows UAC prompts cannot be operated.
- On X11, if your account can write to `/dev/uinput`, Cua Driver creates a virtual keyboard or pointer device when it needs one.

## Privacy

- Cua Driver's telemetry and update checks are turned off. On macOS this takes the one command from the installation instructions.
- Screenshots and window contents go only to the model you configured in Miyu.

## Development

```sh
cargo test --workspace
cargo xtask licenses                            # check third-party licenses and the list
cargo xtask fetch-cua linux-x86_64 <directory>  # download the pinned Cua Driver and verify its SHA-256
```

The design and test results are in [docs/设计.md](docs/设计.md) (Chinese). Pushing a tag `v<version>` builds one `.miyu` file for each system and puts them in a draft release, which is published after a check.

## License

AGPL-3.0-or-later. Cua Driver is under the MIT license. Other third-party dependencies are listed in `THIRD-PARTY-LICENSES.txt`.
