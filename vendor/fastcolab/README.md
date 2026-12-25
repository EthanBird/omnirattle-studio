# fastcolab

Windows 上的 Rust 命令行客户端，配合 [Google 官方 CLI v0.8.1](https://github.com/googlecolab/google-colab-cli/tree/v0.8.1) 使用。官方 `colab.exe` 保持原样。Rust 版可独立完成常用操作，登录、续期和复杂命令仍需要官方 CLI。

## 使用

本机已安装到用户 PATH 下的 `fastcolab.exe`。在其他 Windows x64 机器上可解压压缩包，在该目录将下文的 `fastcolab` 写成 `.\fastcolab.exe`。完整功能及临时会话脚本依赖原版，若目标机器尚未安装，可执行 `uv tool install google-colab-cli==0.8.1`。请保留原版的命令名。

PowerShell 可直接执行以下命令。将 `demo` 换成已经绑定的会话名。

```powershell
fastcolab --help
fastcolab sessions --local
fastcolab shell -s demo
```

进入交互模式后，逐行输入命令。首行和第二行只读本地数据。后面的命令会访问指定运行时。

```text
status --local
log -n 5
ls
py print(6 * 7)
exec -f 'D:\my work\test.py'
exit
```

- `use NAME` 切换会话，`use -` 清除选择。路径含反斜线或空格时用单引号。交互模式支持每行一条命令，多行代码请用脚本文件。退出后没有后台守护进程，远程 VM 继续运行。
- 若服务器上只有一个运行时，且本机没有对应会话名，可在项目目录执行 `.\open-active.ps1`。脚本用官方 Python 环境查询运行时，再用临时配置进入交互模式。首次连接包含 Python 启动、认证和联网时间。多个运行时或没有运行时会中止，不会创建新 VM。仅检验远程目录访问可用 `.\open-active.ps1 -Check`。
- 临时配置退出后删除，历史仍写到原版历史目录。临时名称只在这次交互中有效。脚本能复用本地已记录的 kernel ID。没有 ID 时首次执行代码可能在现有 VM 上启动新内核，不能保证接续浏览器里的 Python 变量。此模式适合访问现有 VM，创建其他会话请使用常规命令。
- `fastcolab sessions` 和 `fastcolab status` 仍走官方在线同步，按官方逻辑刷新凭据和清理失效的本地记录。`--local` 只显示本机快照，不能证明远程 VM 仍存活。

也可用独立进程调用，适合其他脚本或代理。以下命令是示例。

```powershell
fastcolab url -s demo
fastcolab log -s demo -t execution -n 10
fastcolab ls -s demo content
fastcolab exec -s demo --code 'print(42)'
'print(42)' | fastcolab exec -s demo
fastcolab exec -s demo -f .\train.py --timeout 120
fastcolab upload -s demo .\data.csv content/data.csv
fastcolab download -s demo content/out.csv .\out.csv
fastcolab --upstream exec -s demo -f .\example.ipynb
```

## 实现范围

| 操作 | 行为 |
|---|---|
| 帮助、版本、readme、skill | 编译时内置 0.8.1 的资源。`--version` 显示 Rust 程序版本，`version` 为上游兼容版本 |
| url -s、log、JSONL 导出、status --local、sessions --local | 读取本地状态。无类型过滤的 `log -n` 从文件末尾向前查找 |
| ls、upload、download、rm | 使用 HTTP 访问 Jupyter Contents API，交互模式复用连接。下载响应 JSON 最大 1 GiB，上传下载均在内存中处理 |
| exec 的标准输入、--code、UTF-8 脚本 | 原生 WebSocket，流式输出，支持 --env、--timeout、--output-image、SystemExit。连续执行时，同一运行时、内核、会话及令牌可在 45 秒内复用连接 |
| 其他命令 | 交给 PATH 中的 `colab`，包括 new、stop、repl、ssh、实时会话查询、.ipynb 执行、其他格式的日志导出和 url --open |

令牌须有超过 5 分钟的有效期。可直接指定 `-s`，或在本地只有一条有效记录时自动使用该记录。凭据临期或需要消除歧义时回到官方 CLI。Rust 路径跳过官方启动时的更新查询，不自行实现 OAuth。除了 `--config`，官方全局配置选项交给原版解析，不能与 `--code`、`--local` 等扩展混用。可设 `FASTCOLAB_UPSTREAM` 指定原版路径。

本地会话存储和官方共享，使用配套 SQLite 文件锁和原子替换。执行超过 100 毫秒才写入 BUSY。每次执行都会发送代码，记录历史。若秒级时间戳等字段完全一致，省略重复的会话文件替换。历史包含源码和输出，请勿在源码里硬编码秘密。原生路径不会把 `--env` 注入的赋值语句写入历史。遇到连接中断不会自动重发代码，超时也不能证明远程计算已经结束。

原生 WebSocket 直连，不处理企业代理。富文本输出以纯文本为主，图片保存到文件。遇到代理、复杂笔记本渲染或上游版本变化，可使用 `fastcolab --upstream ...` 或原版 `colab`。

## 构建与验证

本机使用 Rust 1.94.1、Windows x64、uv 安装的 google-colab-cli 0.8.1。构建单个可执行文件无需 Python，以下对照测试使用官方包已有的依赖。

```powershell
cargo build --release --locked
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
$python = Join-Path (uv tool dir) 'google-colab-cli\Scripts\python.exe'
& $python tools/check.py
& $python tools/bench.py --output benchmarks.json
```

`tools/check.py` 和 `tools/bench.py` 使用临时用户目录、合成凭据及仅监听 127.0.0.1 的 Tornado 服务。服务校验 HTTP 和 Jupyter 消息，返回预设结果，不执行任意 Python，也不分配 Google 资源。测试覆盖输出对照、二进制文件、超时、断线、退出码、会话锁、并发更新、历史和回退。详见 [测试说明](BENCHMARKS.md) 和 [原始样本](benchmarks.json)。

上游标签、资源来源和许可见 [NOTICE](NOTICE) 及 [LICENSE](LICENSE)。`tools/snapshot.py` 从安装的 0.8.1 重新生成帮助和随包文档。
