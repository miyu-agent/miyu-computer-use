# 电脑操控（computer-use）

简体中文 | [English](README.en.md)

Miyu 的扩展包，让 AI 操作 Windows、macOS 和 Linux 的桌面应用：读取窗口里的控件、点击、输入文字、按键、截图、启动应用。操作尽量在后台进行，不占用你的鼠标和键盘。

```sh
miyu pkg install computer-use
miyu computer-use        # 查看当前使用哪一种方式、是否可以使用
```

安装以后直接告诉 AI 要做什么，例如「在记事本里写一张便条，存到桌面」。

## 各个系统的情况

| 系统 | 使用的方式 | 需要另外安装的 |
|---|---|---|
| Windows 10、11 | [Cua Driver](https://github.com/trycua/cua)，已经包含在包里 | 无 |
| Linux（X11、Wayland） | Cua Driver，已经包含在包里 | 无 |
| [shorinniri](https://github.com/SHORiN-KiWATA/niri) | 桌面自带的 `niri msg agent`，不启动 Cua Driver | 无 |
| macOS | Cua Driver 官方的应用 | 需要，见下文 |

shorinniri 是 niri 的一个分支，`niri msg agent` 只有它提供。官方版本的 niri 按普通的 Wayland 桌面处理。

### macOS

macOS 的「辅助功能」和「屏幕录制」权限只授予签过名的应用，因此包里不包含 Cua Driver，需要你自己安装。没有安装时，运行 `miyu computer-use` 会显示要执行的两条命令，其中一条用来关闭 Cua Driver 的使用数据上报。安装以后，请在「系统设置」里为 CuaDriver 打开这两项权限。

macOS 的部分没有在真机上测试过。

## 限制

- 有些操作在后台做不到，例如在 Windows 的浏览器窗口里按键、滚动、选择下拉项。这时 AI 需要把窗口切到前台，会先征求你的同意。
- 应用启动时可能自己切到前台，AI 看不到这件事。
- 在 Wayland 上，后台打字和按键常常被拒绝，能做多少取决于桌面环境。
- 以管理员身份运行的程序、锁屏和 Windows 的用户账户控制窗口都不能操作。
- 在 X11 上，如果你的账户可以写 `/dev/uinput`，Cua Driver 会在需要时创建一个虚拟的键盘或指针设备。

## 隐私

- Cua Driver 的使用数据上报和更新检查已经关闭。macOS 上需要执行一次安装说明里的那条命令。
- 截图和窗口内容只交给你在 Miyu 里配置的模型。

## 开发

```sh
cargo test --workspace
cargo xtask licenses                       # 检查第三方许可证和清单
cargo xtask fetch-cua linux-x86_64 <目录>  # 下载 cua.toml 里钉住的 Cua Driver，并核对 SHA-256
```

设计和实测结论见 [docs/设计.md](docs/设计.md)。推送标签 `v<版本>` 以后，发版流程会为每个系统打包一个 `.miyu` 文件，放进草稿状态的 Release，核对以后再公开。

## 许可证

AGPL-3.0-or-later。Cua Driver 使用 MIT 许可证，其他第三方依赖见 `THIRD-PARTY-LICENSES.txt`。
