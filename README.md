# sy-windows

SyClip Windows x64 文本同步原型。与主仓库的 sy-proto 并列，独立实现桌面逻辑。网络层从 sy-linux 的 net.rs 适配，强制指定服务端 SHA-256 指纹。协议 v3 通过 TOTP 加入已有同步圈。

## 构建与测试

Arch Linux 安装 mingw-w64-gcc，用现有 rustup stable 添加 x86_64-pc-windows-gnu 目标。脚本只在子进程内选择 rustup 工具链。

```sh
cargo test --locked
# 可选，先构建 ../sy-server 的 release 二进制。测试仅在本机启动临时中继。
./test-relay.sh
./build-win.sh
```

产物位于 `target/x86_64-pc-windows-gnu/release/`。将 `sy.exe` 放在可写的专用目录。需要终端操作时，把 `sy-cli.exe` 放在同一目录，两者共用配对数据。

## Windows 图形界面

在已配对的主窗口中填写「用户名」并保存，新发出的内容会使用该名称。默认用户名为 `Windows`。

双击 `sy.exe`。首次使用时填写圈子名和 Aegis 六位验证码，然后点「加入已有同步圈」。创建圈子时点「创建同步圈」，使用 Aegis 扫描并保存二维码后关闭。

预设主服务器为 `syclip.limnop.com:7788`，客户端使用内置证书指纹校验连接。连接自定义服务器时，在配对窗口填写服务器地址和从可信渠道取得的指纹。

配对后可在主窗口查看连接状态、暂停或恢复同步、查看同步圈状态、发起注销或撤销注销。关闭窗口后继续在托盘运行，点击托盘图标重新打开主窗口。使用「退出 SyClip」停止同步。

## Windows PowerShell

```powershell
.\sy-cli.exe --self-test
.\sy-cli.exe join CIRCLE_NAME
.\sy-cli.exe --background
```

自测只使用随机数据，不碰剪贴板。自定义服务器可用 `.\sy-cli.exe join HOST:PORT CIRCLE_NAME SHA256`。配对凭据用当前用户 DPAPI 保护，保存在 EXE 旁边的 `sy-data/credentials.bin`。同一 Windows 账户可继续使用旧版凭据。

暂停或断线期间的复制不补发。退出后删除专用目录即可清理客户端数据。服务端设备授权需另行撤销。未注册服务、启动项或计划任务。

## 验证范围与限制

- 仅同步单一纯文本表示，UTF-8 上限 1 MiB。只接收最新传输，快速复制可能合并。通过私有剪贴板格式和序列号过滤回写。跳过文件以及含已知隐私标记的内容，无法自动识别所有密码。测试请用独立账户。
- 待人工验证托盘菜单和暂停恢复。目标为连接后空闲 5 分钟私有工作集不超过 15 MiB，同时记录私有提交量和连续复制后的回落情况。
- 图片、历史和开机自启尚未实现。

## Windows 11 实测（2026-12-19）

在 build 26100.2605 的交互桌面运行 x64 Release。使用临时同步圈、测试凭据及 Linux 测试端，未测试正式账户加入。修复读取剪贴板与 OLE 写入冲突后，10 次中文、emoji 和换行文本双向往返通过，无回传循环。连续写入 40 次约 500 KB 文本无写入错误，之后小文本往返通过。大文本未逐条核验到达。

临时中继重启后自动重连。连续 306 秒每分钟采样一次，6 次均有已建立连接，私有工作集 3.01–3.04 MiB，末次总工作集 12.61 MiB，私有提交量 4.54 MiB。结果只代表该机器的文本原型。向隐藏窗口发送 WM_CLOSE 后进程退出，测试目录可删除。

## 圈子管理

Windows Terminal 中执行 `.\sy-cli.exe register CIRCLE_NAME` 在主服务器新建圈子。自定义服务器可用 `.\sy-cli.exe register HOST:PORT CIRCLE_NAME SHA256`。Aegis 扫码保存后按回车关闭。已有配对时使用 `.\sy-cli.exe circle status` 查询、`.\sy-cli.exe circle delete` 申请 15 分钟后注销、`.\sy-cli.exe circle cancel` 撤销。未配对时在命令后追加 HOST:PORT CIRCLE_NAME SHA256，按提示输入 Aegis 码。注销不会删除本机数据。
