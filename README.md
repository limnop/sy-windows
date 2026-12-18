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

产物位于 target/x86_64-pc-windows-gnu/release/sy.exe。将它单独放在可写的专用目录。

## Windows PowerShell

```powershell
.\sy.exe --self-test
.\sy.exe join HOST:PORT USER SHA256
.\sy.exe --background
```

自测只使用随机数据，不碰剪贴板。加入前从可信渠道取得服务器证书的 SHA-256 指纹，替换地址、用户名和指纹，按提示输入六位验证码。配对凭据用当前用户 DPAPI 保护，保存在 EXE 旁边的 sy-data/credentials.bin。相同账户的其他进程也可能解密该文件。

启动后右键托盘图标查看状态、暂停、恢复或退出。暂停或断线期间的复制不补发。退出后删除专用目录即可清理客户端数据。服务端设备授权需另行撤销。未注册服务、启动项或计划任务。

## 验证范围与限制

- 仅同步单一纯文本表示，UTF-8 上限 1 MiB。只接收最新传输，快速复制可能合并。通过私有剪贴板格式和序列号过滤回写。跳过文件以及含已知隐私标记的内容，无法自动识别所有密码。测试请用独立账户。
- 待人工验证托盘菜单和暂停恢复。目标为连接后空闲 5 分钟私有工作集不超过 15 MiB，同时记录私有提交量和连续复制后的回落情况。
- 后续计划按需启动同一 EXE 的 Win32 + Direct2D 设置界面。自启默认关闭，用户开启后只在当前用户启动目录创建一个快捷方式，可主动移除。图片和历史尚未实现。

## Windows 11 实测（2026-12-19）

在 build 26100.2605 的交互桌面运行 x64 Release。使用临时同步圈、测试凭据及 Linux 测试端，未测试正式账户加入。修复读取剪贴板与 OLE 写入冲突后，10 次中文、emoji 和换行文本双向往返通过，无回传循环。连续写入 40 次约 500 KB 文本无写入错误，之后小文本往返通过。大文本未逐条核验到达。

临时中继重启后自动重连。连续 306 秒每分钟采样一次，6 次均有已建立连接，私有工作集 3.01–3.04 MiB，末次总工作集 12.61 MiB，私有提交量 4.54 MiB。结果只代表该机器的文本原型。向隐藏窗口发送 WM_CLOSE 后进程退出，测试目录可删除。

## 圈子管理

Windows Terminal 中执行 `.\sy.exe register HOST:PORT USER SHA256` 新建圈子，Aegis 扫码保存后按回车关闭。已有配对时使用 `.\sy.exe circle status` 查询、`.\sy.exe circle delete` 申请 15 分钟后注销、`.\sy.exe circle cancel` 撤销。未配对时在命令后追加 HOST:PORT USER SHA256，按提示输入 Aegis 码。注销不会删除本机数据。
