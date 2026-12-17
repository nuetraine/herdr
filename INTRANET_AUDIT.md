# Herdr 内网无联网 / 无 SSH 定制版安全审计与部署说明

本分支基于上游 `herdrdev/herdr`（Apache-2.0 协议）在 `nuetraine/herdr` Fork 中完成源码级裁剪与安全加固，面向**内网离线 Windows x86_64 环境**单文件绿色部署，保留完整单机 TUI、ConPTY 终端管理、本地多 Agent 编排及本地离线插件能力。

---

## 一、四项核心裁剪与加固实现

### 1. 彻底移除 SSH 与远程多机能力
- **移除模块与文件**：
  - `src/remote.rs`、`src/remote/*`（`args.rs`、`attach.rs`、`host.rs`、`process.rs`、`restart_policy.rs`、`saved.rs`、`ssh_agent.rs`）
  - `src/cli/machine.rs`、`src/cli/spec/machine.rs`
  - `src/platform/remote_bridge.rs`、`src/platform/remote_bridge_tests.rs`、`src/platform/ssh_agent.rs`
  - 对应远程集成测试 `tests/machine_api.rs`、`tests/machine_setup.rs`、`tests/remote_attach.rs`
- **裁剪入口与行为**：
  - 移除 `--remote`、`--remote-keybindings`、`--machine`、`--handoff` CLI 参数，以及 `machine`、`remote-api-bridge`、`remote-client-bridge` 子命令。
  - `src/cli/target.rs` 精简为纯本地路由（`is_remote()` 恒返回 `false`）。
  - `src/client/endpoint/catalog.rs` 禁用已保存 SSH 主机加载（`load()` / `load_profiles()` 恒返回空）；`src/client/endpoint/supervisor.rs` 对 `ConnectTarget::Ssh` 直接返回 `Unsupported` 错误。
  - `src/api/server.rs` 禁用 `SshAgentRegistry`，`ServerCapabilities.ssh_agent_registration` 恒为 `false`，`server.ssh_agent.register` 恒返回 `ssh_agent_unavailable`。
  - `src/config/model.rs` 保留 `[remote]` / `remote_image_paste` 字段解析以兼容旧配置文件而不触发未知键告警，但运行时完全不执行任何 SSH、SCP、SFTP 或远程桥接逻辑。

### 2. 彻底移除在线更新、联网公告及隐蔽外联能力
- **移除模块与文件**：
  - `src/update.rs`、`src/product_announcements.rs`
  - `src/noninteractive_process.rs` 移除 `curl_command()` 封装。
- **裁剪入口与行为**：
  - 移除 `herdr update`、`herdr channel`、`herdr server update-agent-manifests` 子命令。
  - `src/build_info.rs` 仅保留纯离线语义化版本解析结构 `Version` 及只读提示函数，不引入任何网络请求。
  - `src/app/mod.rs`、`src/app/runtime.rs` 彻底关闭后台版本检查（`herdr-update-check`）、后台检测规则更新（`herdr-manifest-check`）及产品公告拉取/加载。
  - `src/detect/manifest_update.rs` 移除 `DEFAULT_CATALOG_URL`（`https://herdr.dev/agent-detection/index.toml`）及 `curl` 调用，`check_and_update()` 恒返回禁用错误；保留本地 manifest 文件加载与引擎版本校验。
  - `src/config/model.rs` 将 `UpdateConfig::default()` 的 `version_check` 与 `manifest_check` 默认值设为 `false`。

### 3. 仅移除插件在线安装，保留本地离线插件加载
- **裁剪内容**：
  - `src/cli/plugin/bindings.rs` 移除 `plugin install` 与 `plugin update` 子命令。
  - `src/cli/plugin.rs` 移除 `GithubPluginSource`、`git clone` / `git fetch` 远程拉取及 GitHub 插件构建安装流程；调用 `herdr plugin install` 或 `herdr plugin update` 时直接返回错误码 `2` 并提示使用本地路径链接。
- **保留能力**：
  - 完整保留本地离线插件机制：`herdr plugin link <local-path>`、`unlink`、`uninstall <plugin_id>`、`list`、`enable`、`disable`、`reload`、`config-dir`、`action`、`log`、`pane`，以及全部本地 `plugin.*` JSON API。
  - 保留 `src/persist/plugin_registry.rs`、`src/app/api/plugins/*` 本地插件清单校验、加载与运行期执行能力。
- **测试覆盖**：
  - `src/cli/plugin.rs` 新增单元测试 `online_plugin_install_and_update_are_disabled` 与 `local_offline_plugin_loads_and_validates`。
  - `tests/cli/plugins.rs` 保留本地插件链接/列表/动作/面板测试，并新增 `plugin_online_install_and_update_are_blocked`。

### 4. 硬性禁用屏幕历史落盘，保留本地控制通道
- **硬性禁用落盘**：
  - `src/app/mod.rs` 强制 `persist_pane_history = false`，配置热重载与启动恢复均不再读取或启用 `experimental.pane_history`。
  - `src/app/session.rs` 强制 `history = None`，不再调用 `capture_history`。
  - `src/persist/io.rs` 将 `load_history()` 恒返回 `None`，`save_history_to_path()` 恒调用 `clear_path()` 清理而不写入 `session-history.json`。
  - 即使手动在 `config.toml` 中设置 `pane_history = true`，也不会采集、写入或加载 `session-history.json`。
- **保留能力与安全权限**：
  - 完整保留运行期内存 scrollback、重启后工作区/标签页/目录布局恢复及 Agent 会话恢复能力。
  - 确认 `src/platform/windows.rs` 中的 Windows Named Pipe 严格 SDDL 权限 `D:P(A;;GA;;;SY)(A;;GA;;;OW)`（仅允许 `SYSTEM` 与当前所有者完全访问）保持原样未改动，确保单机多 Agent 本地 IPC 控制通道安全可用。

---

## 二、静态源码审计与二进制审计结论

### 1. 静态源码审计
对 `src/`、`crates/`、`build.rs`、`Cargo.toml` 全仓扫描以下敏感标识：
- 外部更新/清单 URL：`herdr.dev/latest.json`、`herdr.dev/preview.json`、`herdr.dev/agent-detection`、`formulae.brew.sh` -> **0 命中**
- HTTP/下载工具与库：`curl_command`、`"curl"`、`"wget"`、`Invoke-WebRequest`、`Invoke-RestMethod`、`reqwest`、`ureq`、`hyper::` -> **0 命中**
- 通用网络套接字：`TcpStream`、`UdpSocket`、`tokio::net` -> **0 命中**（`std::net::Shutdown::Both` 仅用于本地 Unix Domain Socket，Windows 编译目标不包含该分支）
- SSH / 远程 git 拉取：`Command::new("ssh")`、`scp`、`sftp`、`ssh-add`、`ssh-agent`、`git clone`、`git fetch`、`git ls-remote` -> **0 命中**

### 2. Windows x86_64 编译与二进制审计
由 `.github/workflows/intranet-windows-x86_64.yml` 在原生 `windows-latest`（`x86_64-pc-windows-msvc`）环境自动执行：
1. 静态安全门禁检查；
2. `cargo test --locked --target x86_64-pc-windows-msvc` 全量单测与集成测试；
3. `cargo build --locked --release --target x86_64-pc-windows-msvc` 发布构建；
4. 对生成的 `herdr.exe` 进行二进制字符串扫描与 `dumpbin /dependents` 导入 DLL 审计，并生成 `SHA256SUMS.txt`；
5. 打包上传 `herdr-intranet-windows-x86_64` 产物（含 `herdr.exe`、`LICENSE`、`INTRANET_AUDIT.md`、`SHA256SUMS.txt`）。

---

## 三、Windows x86_64 绿色部署与本地离线插件使用

### 1. 绿色部署（无需管理员权限）
1. 将发布包中的 `herdr.exe` 解压至任意有写权限的目录（例如 `D:\Tools\herdr\herdr.exe`），可按需将该目录加入用户环境变量 `PATH`。
2. 校验完整性（PowerShell）：
   ```powershell
   Get-FileHash .\herdr.exe -Algorithm SHA256
   ```
   与随附 `SHA256SUMS.txt` 核对一致即可运行。
3. 首次运行直接执行 `herdr.exe`，配置文件默认位于 `%APPDATA%\herdr\config.toml`（或通过 `HERDR_CONFIG_PATH` 指定）。

### 2. 本地离线插件使用方式
1. 将内网审核通过的插件目录拷贝至本地磁盘（目录内须包含有效的 `herdr-plugin.toml`）。
2. 注册本地插件：
   ```powershell
   herdr.exe plugin link D:\path\to\local-plugin
   ```
3. 查看与管理本地插件：
   ```powershell
   herdr.exe plugin list
   herdr.exe plugin enable <plugin_id>
   herdr.exe plugin disable <plugin_id>
   herdr.exe plugin reload <plugin_id>
   herdr.exe plugin unlink <plugin_id>
   ```

### 3. 宿主机与网络隔离提醒
- 本二进制本身**不发起任何外联网络请求、不调用 SSH/curl**，但用户在终端窗格内运行的 Shell 或 AI Coding Agent 进程仍继承宿主机系统权限。
- 在高敏感内网环境中，建议配合 Windows 防火墙出站规则或沙箱策略对终端子进程的网络访问进行统一管控，并在插件链接前对本地 `herdr-plugin.toml` 及其可执行脚本做独立代码审查。
