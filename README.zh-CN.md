# Righty

**Get the right agent for the job.**

[English](README.md) · **简体中文** · [Righty Mobile](#righty-mobile) · [下载安装包](https://github.com/HeyXinbo/Righty/releases/latest)

在 Codex 桌面输入框里输入 `@`，选一个有名字的机器人，把任务交给它绑定的本机 CLI。回复会回到发起任务的聊天。

| 选择 | 运行程序 | 初始配置 |
| --- | --- | --- |
| `@Creator` | Antigravity CLI (`agy`) | Gemini 4 Neon Medium，负责创作、改写和编辑 |
| `@Tasker` | Grok CLI (`grok`) | Grok 4.7，推理强度 high，负责轻量任务和事实核对 |
| `@Researcher` | Antigravity CLI (`agy`) | Gemini 4 Hydrogen High，负责调研 |
| `@Architect` | Codex CLI (`codex exec`) | 使用 `gpt-6.3-astra` 设计技术方案和系统架构，推理强度为 `max` |
| `@Coder` | Codex CLI (`codex exec`) | 使用 `gpt-6.3-astra` 编码和审查，推理强度为 `high` |
| `@Reviewer` | Antigravity CLI (`agy`) | Gemini 4 Carbon Medium，独立审核质量和风险 |

## Righty Mobile

在手机上继续 Mac 上的 Codex 会话，查看实时回复、补充要求，或在命令执行前处理审批。手机浏览器和 [Android 应用](src/mobile/android/README.md) 都能使用，Codex 和各个 CLI 仍在 Mac 上运行。

| 按最近活动查看项目 | 在回复中插话 | 添加附件 |
| :---: | :---: | :---: |
| ![按项目分组并搜索会话](src/mobile/docs/projects-zh.png) | ![撤回、编辑排队消息或插话](src/mobile/docs/chat-zh.png) | ![深色模式下选择拍照、相册或文件](src/mobile/docs/attachments-zh.png) |

*截图中的项目和消息均为示例。*

### 连接手机

1. [在 Mac 上安装 Righty](#macos-图形安装)。在运行 macOS 13 或更高版本的 Apple 芯片 Mac 上，安装后会自动启动 Righty Mobile。保持 Mac 唤醒并联网，点击菜单栏 **R → 配对手机**，显示一次性二维码，5 分钟内有效。
2. **同一 Wi-Fi 下**，用手机相机扫码，在浏览器中打开链接，点击「配对并进入」。如果出现本地证书提示，请先与 Mac 上的 SHA-256 指纹核对。
3. **外出访问时**，先在 Mac 上[通过 Cloudflare Tunnel 配置专用 HTTPS 域名](src/mobile/README.md#使用-cloudflare-tunnel-在外访问)。可用浏览器扫公网配对码，也可在 Android 8.0 及以上设备上从 [GitHub Releases](https://github.com/HeyXinbo/Righty/releases/latest) 下载并安装 `Righty-<版本>-android.apk`。打开应用点「扫码连接 Mac」，扫码并核对域名。应用和浏览器需分别配对。

APK 默认连接 `righty.redig.ai`。使用自己的 Mac 时，扫该 Mac 的公网配对码，或点配对页底部的域名切换服务器。应用要求使用受信任的 HTTPS 域名和 443 端口，局域网 IP 请用浏览器打开。公网隧道只连接 Righty 桥接服务，请勿公开 Codex App Server。随时可在 Mac 菜单栏点 **R** 暂停访问或撤销设备。

### 在手机上工作

- **查找和新建会话**　项目和组内会话都按最近更新时间排序，可搜索项目、会话标题和摘要。点项目旁的 **＋**，发送第一条消息后才创建会话。不同会话可以同时运行。
- **选择机器人和模型**　在光标处输入 `@` 选择机器人。同一条消息可以多次选择，例如「请 @Coder 实现，再请 @Reviewer 审核」。点模型名调整模型、推理强度和速度。打开旧会话也可以先选模型，发送时会自动恢复空闲会话。
- **跟进任务和插话**　实时查看回复和工具执行进度，处理审批或停止回复。回复期间发送的新消息会自动排队，可撤回、编辑，或点「插话」把要求补充到当前轮。
- **远程预览网页**　在 Mac 上启动项目的 HTTP 开发服务，点击回复中的 localhost 链接或选择 **Righty → 网页预览**。[配置独立预览域名](src/mobile/README.md#配置网页预览)后，由手机直接渲染页面，支持触控、键盘、浏览器打开和 WebSocket 热更新。兼容模式保留 Mac 浏览器画面。
- **发送附件和阅读结果**　点输入框内的 **＋** 选择拍照、相册或文件。照片可预览，点发送才上传。打开会话图片或图片附件，点右上角的下载图标即可保存原图。点击已发送的附件或回复中的项目文件链接即可预览，也可以点右上角 Righty 图标，在「会话文件」中查找已加载消息里的文件。支持 Markdown、静态 HTML、代码行定位、PDF 翻页放大、工作表切换和 Word、PowerPoint 文本预览。
- **切换语言与外观**　点会话列表左上角的 Righty 图标，进入「语言与外观」，可切换简体中文和 English，选择浅色、深色或跟随系统。

实时插话和审批要求两端连接同一个 Codex App Server。如果会话仍由桌面端独占，消息会沿用原模型设置排队，有时需要等桌面端再次打开该会话才会执行。共享会话也可能无法调用桌面端的浏览器工具。

**版本更新**　Android 应用会自动读取 [version.json](version.json) 中的移动端版本。也可以点会话列表左上角的 Righty 图标，选择「检查更新」。点「立即更新」后会下载并校验 APK，再由你确认系统安装提示。浏览器使用 Mac 提供的网页，更新 Mac 桥接服务即可使用新版网页。更多配对、权限与排查说明见[移动端指南](src/mobile/README.md)。

## 安装

Righty 是一个独立的 Rust 可执行文件，提供适用于 Apple 芯片 Mac 的安装包。请先安装支持 `codex plugin` 的 Codex CLI 并登录。用到 Antigravity 或 Grok 时再安装并登录 `agy` 或 `grok`。安装成品无需 Python、uv 或 Rust 工具链。

### macOS 图形安装

1. 从 [GitHub Releases](https://github.com/HeyXinbo/Righty/releases/latest) 下载适用于 Apple 芯片 Mac 的稳定版安装包 `Righty-<版本>-macos-aarch64.dmg`。
2. 双击 DMG，打开里面的 **Install Righty.pkg**，按提示为当前用户安装。
3. 重启 Codex 刷新桌面插件。如需在手机上使用，请按[连接手机](#连接手机)中的步骤配对。

DMG 内含完整安装文件。当前 PKG 未使用 Apple Developer ID 签名，也未经过 Apple 公证。如果 macOS 阻止安装，请使用下方的命令行方式。

### Apple 芯片 Mac 命令行一键安装

稳定版发布后，在终端运行以下命令。需要 curl 和 OpenSSL。

```sh
curl -fsSL https://github.com/HeyXinbo/Righty/releases/latest/download/install.sh | sh
```

从 0.2.9 起，Linux 用户可从源码构建。从源码构建 macOS 发布版还需 Xcode 命令行工具。运行移动端集成测试时需要 uv。从源码安装时，在项目根目录用稳定版 Rust 运行 `cargo build --release --locked && ./target/release/righty install`。

### 验证安装

PKG 和一键安装脚本都会校验 Righty 发布清单的签名与二进制文件的 SHA-256，安装到 `~/.local/bin/righty` 并自动注册 Codex 插件。两种方式共用自动更新机制。重新安装或从旧版迁移会保留已有配置、指令和任务记录。

运行 `~/.local/bin/righty doctor` 检查各 CLI 与插件。若终端找不到 `righty`，可执行 `export PATH="$HOME/.local/bin:$PATH"`。如果 Codex CLI 安装在自定义目录，请在能够运行 `codex` 的终端中使用一键安装命令。

如果 Mac 安装器提示脚本运行失败，可在 `~/Library/Logs/Righty/install.log` 查看实际调用的 Codex CLI 路径、版本和错误信息。图形安装器与终端可能会使用不同的 CLI。Righty 0.2.1 已兼容旧版 CLI 的纯文本列表。如果安装 0.2.0 时出现 `unexpected argument '--json'`，直接运行新版安装包即可，无需删除已有配置。

在 Codex 桌面打开一个本地项目会话，输入 `@Coder` 并从候选中选中插件，再输入「审查当前 diff，重点看重试会不会重复发布」。已打开的 App 如尚未刷新插件列表，可重新启动。可用以下命令检查已安装的角色。

```sh
codex plugin list --marketplace righty
```

参见[配置示例](#配置示例)，查看一份完整的 `bots.toml` 和五个指令文件的写法。

### 一次开启 Righty 工具自动授权

如果信任这份配置中的所有机器人和小队，可在首次安装时运行 `righty install --auto-approve`。已有安装使用以下命令。

```sh
righty sync --auto-approve
righty doctor
```

重新打开 Codex 会话。以后新增或改名角色，只需运行 `righty sync`。Righty 按实际角色 ID 设置各插件的 [MCP 服务器默认审批模式](https://developers.openai.com/plugins/build/plugins#configure-installed-server-policy)，覆盖该服务器当前和未来的工具，包括小队分派。已有服务器默认值和单工具规则会保留。用 `righty doctor` 查看每个角色的默认值和单工具覆盖数量。

选择保存在当前 `CODEX_HOME`（默认 `~/.codex`）对应的 Righty 记录中，绑定本次使用的 `bots.toml` 路径。切换配置文件时需重新选择。运行 `righty sync --reset-approvals` 停止自动授权并撤销 Righty 写入且仍为 `approve` 的默认值。使用自定义配置时，各命令都带上相同的 `--config /绝对路径/bots.toml`。

如果看到 `MCP tool call requires approval, but approval policy is never`，请检查该角色是否显示 `MCP default approve`，以及是否存在要求确认的单工具规则。此选项只影响 Righty 插件的 MCP 调用。其他插件、全局审批策略、沙箱和发布审核保持原样。收到 `requires_host_execution` 表示工具已返回，后续命令仍受宿主执行权限约束。

## 更新及卸载

使用默认配置时，插件启动或处理请求时会检查是否到期，默认每 24 小时在后台检查一次稳定版。更新检查无需专用常驻进程。下载和验签失败不会影响当前版本。升级会等待正在执行的任务结束，原子替换文件并重新同步插件。新版本自检或同步失败时会尝试恢复旧版。已打开的 Codex 会话可重新连接插件或重启应用以加载新版本。

在 `~/.config/righty/bots.toml` 中编辑可选的 `[righty]` 表。设为 `auto_update = false` 可关闭自动更新。间隔支持正整数加 `m`、`h` 或 `d`。可将渠道改为 `beta` 来跟踪预发布版。

```toml
[righty]
auto_update = true
update_interval = "24h"
channel = "stable"
```

```sh
righty version
righty list
righty doctor
righty update --check
righty update
righty rollback
righty uninstall
```

`righty rollback` 回到上个二进制版本，并跳过刚撤回版本的自动更新。手动执行 `righty update` 可以重新安装。更新日志位于 `~/.local/share/righty/updates/update.log`。通过 Homebrew 安装时由 Homebrew 负责升级。使用自定义配置时，更新和回滚命令也应带上 `--config`。卸载后保留配置、指令和运行历史。参见[发布说明](RELEASING.md)。

## 配置角色

在 `[bots.<id>].instructions` 中写明角色的通用职责、工作方法和交付标准。单独点名和小队分派都会把这段指令传给成员的 CLI。业务流程、交接条件和验收要求写在 `[squads.<id>].instructions` 中，由 Codex 队长读取，分派时把相关要求和材料传给成员。例如，Reviewer 负责独立核实依据。WeChat-Article 则要求主编提供稿件和来源，让 Reviewer 在排版前明确给出审校结论。

首次同步会创建 `~/.config/righty/bots.toml`。每个角色有稳定的 ID、自定义显示名称、CLI、模型和指令。新安装使用仓库内的初始配置。[查看默认配置](righty/defaults.toml)

编辑已有角色的配置表可以调整其职责。要新增角色，请使用新的 ID 和显示名，保存后运行同步。

```toml
[bots.reviewer]
name = "Reviewer"
provider = "agy"
model = "gemini-4-carbon-medium"
instructions = "依据任务目标独立审核，核实证据，按影响列出问题并说明待核实项。除非明确要求，否则不修改审核对象。"
timeout = 1800
idle_timeout = 600
```

用 `provider` 选择 `agy`、`grok` 或 `codex`。三者都可配置 `model` 和 `effort`，省略的字段由 CLI 自行决定。Righty 会原样传递模型 ID，包括 `gemini-4-neon-high` 这类带档位的名称。`effort` 分别对应 Antigravity 的 `--effort`、Grok 的 `--reasoning-effort` 和 Codex 的 `model_reasoning_effort`。

Architect 和 Coder 默认使用 `model = "gpt-6.3-astra"`。Architect 使用 `effort = "max"`，Coder 使用 `effort = "high"`。模型是否可用取决于 CLI 版本和账号。如果本机安装了多个版本，可在该角色的配置表中用 `executable` 指定 CLI 可执行文件的绝对路径。省略时，Righty 按 `PATH` 查找对应的 CLI。

修改 CLI、模型、指令、推理强度或超时后，下次调用即会读取。新增、改名或删除角色后，在任意目录运行 `righty sync`。也可以用 `righty --config /absolute/path/bots.toml sync` 选择配置文件。同步生成的 marketplace 默认位于 `~/.local/share/righty`。

省略 `sandbox` 时，当前会话的 shell 默认以跳过工具确认、关闭 CLI 沙箱的方式启动成员。成员可修改宿主进程有权访问的文件。单独点名和小队分派都使用此设置。要单独限制某个成员，可给 Codex 设置 `read-only` 或 `workspace-write`；给 Antigravity 或 Grok 设置 `read-only` 会启用对应 CLI 的计划模式和沙箱。

Antigravity 通过标准输入接收一条 stream-json 消息。非交互调用遇到需要确认的工具且未产出答复时，Righty 返回 `permission_denied` 和被拒的操作类型。已有 diff 或源码片段时，可以随任务一起传给成员。

## 配置小队

在 Codex 输入框选择 `@Studio`，例如「请让 Researcher 比较这两个方案，再让 Creator 根据比较结果写一段建议」。所有小队均由当前 Codex 会话担任队长，读取成员职责和小队指令，选择成员并给出具体任务。成员返回后，队长可以把相关成果传给下一位成员、交付最终结果，或说明需要补充什么。

新安装默认包含 Studio 和 WeChat-Article。下面展示其配置结构。要创建另一支小队，复制此配置并修改小队 ID、显示名和成员列表。`members` 列出可接单的 Bot。每个 Bot 可参加多个小队。

```toml
[squads.studio]
name = "Studio"
members = ["creator", "researcher", "coder", "tasker"]
instructions = "按需选择成员，分派时明确任务、相关材料和验收条件。核对每次结果后再决定下一步或交付。"
max_handoffs = 3
```

新增、改名或删除小队后运行 `righty sync`，已有小队的指令和名单在下次调用时生效。旧配置中的 `leader` 字段会被忽略，只有 `members` 中列出的 Bot 才参与分派。

每个成员只与 Codex 队长交互。队长根据小队指令和实际结果决定下一步，负责传递材料、验收结果和执行明确交给队长的操作。成员职责范围内的工作和返修都要分派。插件通过 MCP 服务级指令下发通用调度规则，启动和恢复小队时还会在 `system_prompt` 字段中返回同一份规则。宿主自行管理原生系统消息。

成员执行报错后，队长先检查操作是否已部分生效，确认可以安全重试，再用最新修订号向同一成员重派原任务，可在上下文中补充纠正信息。同一轮小队运行中，只有同一成员执行相同任务文本连续报错两次，`fallback_allowed` 才会变为真。取消、中断和重复发送同一请求都不能获得代办资格。审核结论为需修改也属于正常交付。

代办只限当前失败的这一项。队长用 `record_fallback_<小队名>` 登记代办结果后继续分派。程序会校验资格、单独记录代办并清除本次资格，拒绝对空任务或尚未解决的分派直接结单。插件无法检查宿主在工具之外自行完成的工作。

### 并发分派

例如「@Studio，让 Researcher 比较两种存储方案，同时让 Tasker 整理已有需求。两人都返回后，再让 Coder 给出实施建议。」

队长通过一次 `assign_parallel_<小队名>` 分派互相独立的任务。`assignments` 每项包含成员 `member`、任务 `task` 和可选的 `context`，同一批中每位成员只出现一次。单人任务继续使用 `assign_<小队名>`。成员共享工作目录，Righty 不隔离文件写入。需要前序结果或会改动同一文件的任务应分步执行。

整批共用一个运行 ID 和起始修订号。只要包含可写成员，Codex 就在当前会话中执行一条批量命令。各成员使用自己的 CLI、模型和超时设置，结果完成一项就保存一项，最终按分派顺序返回。断线后可用 `status_<小队名>` 和 `details=true` 查看记录。响应丢失时，用原修订号和原任务列表重发同一次请求。下一步使用返回的最新修订号。

分派前检查剩余额度能否容纳整批，默认额度为 3 次。每个成功的成员交付占 1 次，失败、中断和队长代办不计入。部分失败时暂停后续步骤，仅对 `failed_assignments` 中未解决的成员重派原任务。每个成员的连续失败次数和代办资格单独计算。

## 配置示例

如果默认配置文件不存在，首次执行 `righty sync` 会创建以下目录和文件。下方示例定义了六个 Bot 和一个小队。包含 Studio 的完整配置见 [defaults.toml](righty/defaults.toml) 和 [instructions/](righty/instructions)。

```text
~/.config/righty/
├── bots.toml
└── instructions/
    ├── wechat-article.md
    ├── wechat-cover.md
    ├── wechat-redig.md
    ├── wechat-publish.md
    └── wechat-style.md
```

### `bots.toml`

将下面的 TOML 与后面的五份 Markdown 文件按上图保存，即可组成一套独立配置。已有配置请修改对应的表，避免重复定义同一个 ID。`members` 中填写 `coder` 这样的 Bot ID，`name` 则是 Codex 中显示的名称，例如 `Coder`。

```toml
[righty]
auto_update = true
update_interval = "24h"
channel = "stable"

[bots.researcher]
name = "Researcher"
provider = "agy"
model = "gemini-4-hydrogen-high"
instructions = "查找一手来源，列出日期、证据和信息缺口。"

[bots.tasker]
name = "Tasker"
provider = "grok"
model = "grok-4.7"
effort = "high"
instructions = "完成轻量任务，直接返回结论和待核实项。"

[bots.creator]
name = "Creator"
provider = "agy"
model = "gemini-4-neon-medium"
instructions = "面向目标读者撰写和修订内容，保留已核实的事实。"

[bots.reviewer]
name = "Reviewer"
provider = "agy"
model = "gemini-4-carbon-medium"
instructions = "对照目标独立审核，给出结论和每个问题的依据。"

[bots.architect]
name = "Architect"
provider = "codex"
model = "gpt-6.3-astra"
effort = "max"
instructions = "根据目标和约束设计技术方案，解释关键取舍、实施步骤和验收标准。默认只提供设计。"

[bots.coder]
name = "Coder"
provider = "codex"
model = "gpt-6.3-astra"
effort = "high"
instructions = "按要求实现变更，说明验证结果。"

[squads.wechat-article]
name = "WeChat-Article"
members = ["researcher", "tasker", "creator", "reviewer", "coder"]
max_handoffs = 11
instructions = """
@include instructions/wechat-article.md
@include instructions/wechat-cover.md
@include instructions/wechat-redig.md
@include instructions/wechat-publish.md
@include instructions/wechat-style.md
"""

[drafts.wechat-article]
wechat = ["article.html", "cover.png"]

[squads.wechat-article.required_files]
redig = ["articles/*/index.html", "redig-entry.html"]

[publishing.wechat-article]
redig = "https://redig.ai/articles/"
```

### `instructions/` 下的文件

以下五个示例分别保存到对应文件中。点击文件名可查看内置完整版。Bot 和小队都可以混用内联文字与本地 `.md`、`.txt` 文件。每个 `@include` 单独占一行，按出现顺序加载。相对路径从 `bots.toml` 所在目录算起，也支持绝对路径和 `~/`。

Codex 队长读取小队的全部指令。用 `## @coder` 标记的段落还会在本小队分派任务时直接交给 Coder，范围到下一个二级标题或合并后的指令末尾为止。

#### [`instructions/wechat-article.md`](righty/instructions/wechat-article.md)

```markdown
## 创作与审核
材料充分时，并发安排 Researcher 收集来源、Tasker 独立核查关键事实。
Creator 撰写初稿，Reviewer 明确给出通过结论或必须修改的内容。
审校通过后，先让 Coder 生成微信版 article.html，再制作 Redig 页面和目录条目。
主编将两份 HTML 和 1280px、390px、320px 下的整页截图交给 Reviewer 复核。
发现差异交回 Coder 修改，重新渲染后再请 Reviewer 复核，通过后提交人审。
将文稿、微信封面、两份预览、目录条目和相关资源一起提交人工审核，等待用户反馈。
```

#### [`instructions/wechat-cover.md`](righty/instructions/wechat-cover.md)

```markdown
## 微信公众号封面
交付微信版时，Codex 主编根据审定稿用内置图像生成工具创作一张横版封面。
选取能表达文章核心观点的具体场景。整张图无文字、字母、数字、标识或水印。
生成后和复用前检查原图及宽幅、方形裁切。发现字样、偏题或主体被裁掉时重新生成。
将通过检查的图片保存为稿件目录下的 cover.png。
封面与 article.html 一起送审，换图后重新送审。只做网站时跳过。
```

#### [`instructions/wechat-redig.md`](righty/instructions/wechat-redig.md)

```markdown
## @coder
制作 Redig 版时，先读取 my-website/articles/ 下另外两篇已上线的公众号文章。
采用站内已有结构和样式，保留全文的信息与视觉层次。
生成 my-website/articles/<slug>/index.html，复用 /brand.css 和 /articles/article.css。
在稿件目录的 redig-entry.html 中保存一条完整的列表项，保留网站原目录不动。
去掉微信复制按钮和内联样式。不要提交或推送。

## @reviewer
复核 Redig 转版时，逐段对照原始 article.html、最新网站 HTML 和两版桌面及手机整页截图。
允许网站样式和导航差异，检查内容、顺序、强调、配图、链接和可读性，注明问题位置与宽度。
给出通过、需修改或证据不足的结论。仅通过后送人审。
```

#### [`instructions/wechat-publish.md`](righty/instructions/wechat-publish.md)

```markdown
## Codex 队长负责发布
微信端先调用 check_draft_wechat_article，再由 Codex 用 Computer Use 核对账号和作者。
从 article.html 复制富文本并粘贴到编辑器，单独上传同一版 cover.png 并核对裁切。
只保存草稿，确认已保存后立即停止。严禁点击发表、发布、群发、定时或确认入口。
按钮含义不明确时停止操作。用户授权网站发布时，仅为 redig 登记发布操作。
将审定条目合入 articles/index.html，更新 sitemap.xml，只提交本篇变更。
推送网站仓库的 main 分支触发 Vercel 自动部署，核验线上文章后记录正式链接。
结果不明时先核实，避免重复发布。
```

#### [`instructions/wechat-style.md`](righty/instructions/wechat-style.md)

```markdown
## @coder
仅用于微信公众号 HTML。正文 16px，行高 1.88，文字颜色 #273439。
小标题 20px，左侧边线颜色 #13776e。将样式写入元素的 style 属性。
分别提供复制标题、摘要和正文的按钮。
复制正文时从摘要开始，排除标题和工具栏。
```

### 让配置生效

只引用可信的本地文件。修改指令文件后，下次调用自动读取，无需同步。文件缺失、内容为空或嵌套引用都会报错。新增、改名或删除 Bot 或小队后，在任意目录运行 `righty sync`。

同步会保留已有配置。升级时，从 [instructions/](righty/instructions) 补齐缺少的文件，按需合并对应的 TOML 配置表。使用前请核对网站目录、渠道地址和发布步骤。

## 人工审核与发布

可以从包含稿件和 `my-website` 的共同工作区启动，也可以直接打开 `my-website` 并将稿件放入 `drafts/`。默认先生成微信版 `article.html`，再生成网站版 `my-website/articles/<slug>/index.html`。网站目录条目 `redig-entry.html` 先保存在稿件目录。Codex 主编用内置图像生成工具制作一张微信封面 `cover.png`，与两份预览一起交给用户审核。仅换封面时复用正文，单独发布网站时无需微信封面。可选的 `required_files` 按渠道指定要纳入审核的文件，每个相对路径模式都要匹配至少一个项目内的送审文件。授权与开始发布时都会检查。仅有微信稿的旧版本需要补做网站版并送审后才能发布到网站。

**微信公众号只保存草稿。** 在本机 `instructions/wechat-publish.md` 或本次请求中指定作者。`[drafts.wechat-article]` 定义草稿必需的 HTML 和封面。主编先校验文件，再用 Computer Use 在默认浏览器保存草稿，确认保存后立即停止。Righty 拒绝微信正式发布请求，恢复任务时撤销未完成的旧发布授权。浏览器操作由宿主遵循指令执行，Righty 无法禁用网页上的按钮。

微信草稿和 redig.ai 正式发布同时进行时，只给 `redig` 正式发布授权。Codex 更新文章目录和站点地图，只提交本篇变更，推送网站仓库的 `main` 分支。Vercel 自动部署后，Codex 核对线上文章，分开报告两个渠道的结果。

1. 点名 `@WeChat-Article` 创作。审校和排版完成后，主编通过 `submit_review_wechat_article` 登记项目内的交付文件，保存版本快照和 SHA-256，停在 `awaiting_review`。默认交付本地预览。
2. 在原对话提意见，或在同一项目点名小队并给出文章标题和版本。主编通过 `recent_wechat_article` 和 `status_wechat_article` 恢复原任务。每轮人工修改都有独立分派额度。排版调整由 Coder 处理，内容修改重新经过创作、审校和排版。每次 Redig 转版或返修后，Reviewer 重新对照原始 HTML 复核整篇。新版本需要重新人审。
3. 只说“审核通过”不会授权发布。可以说“@WeChat-Article，Multica 文章 v2 审核通过，只发布到 redig.ai”。之后可追加“把同一版保存到公众号草稿箱”，无需重新创作。

主编记录用户原话、版本、哈希和选定渠道。用户身份和真实意图由宿主判断。Righty 校验源文件与快照、渠道及发布记录后，才为单一渠道登记一次发布操作。Codex 主编通过 Computer Use 操作微信公众号，通过网站仓库和部署流程发布网站。工具只管理本地状态，不会自行发文或推送代码。

各渠道分别记录核实过的正式 URL。仅确认未发出时才登记 `failed` 并重试。结果不明时登记 `unknown`，先核实该渠道再继续，其他已授权渠道仍可独立处理。请求丢失时先查状态，每次操作使用最新修订号。同一版本已成功的渠道禁止重复发布，新版本会提示更新原地址。请沿用同一运行 ID。

运行记录和版本文件位于 `~/.local/state/righty/runs` 或对应的 `$XDG_STATE_HOME` 目录。旧文章任务仍可按 ID 恢复。其他小队也可用 `[publishing.<小队ID>]` 设置渠道 ID 和以斜杠结尾的 HTTPS 地址前缀，为新任务启用人审。

## 工作方式

每个角色安装为独立的 Codex 插件，包含一条委派指令和一个由 Rust 可执行文件提供的本地 stdio MCP 服务。主会话将本次任务、实际工作目录和必要的前文交给工具。运行器校验目录属于 MCP 客户端声明的项目范围；客户端未声明根目录时，使用 MCP 进程的启动目录。运行器从配置读取模型，用参数数组启动 CLI，并返回本次运行的 ID、状态、模型信息和最终答复。

每次调用都是独立任务。需要引用前文时，主会话会提取相关内容。默认总时限为 1800 秒，连续无标准输出的时限为 600 秒，分别用 `timeout` 和 `idle_timeout` 配置，范围均为 1 至 3600 秒。已有显式 `timeout` 配置继续表示总时限。收到标准输出会重置无活动计时，stderr 单独输出不会重置。Grok 的 JSON 输出可能一直等到最终答复才出现，其无活动时限需要覆盖这段等待。CLI 失败、超时和缺少最终输出都会返回错误。调用取消时，运行器会结束本次 CLI 进程组。子 Codex 禁用插件加载以避免重复点名。

[Rust 插件](src/plugin/)在 Mac 上运行。[手机网页](src/mobile/web/)使用 HTML、CSS 和 JavaScript。[Android 应用](src/mobile/android/)通过 Java WebView 复用同一套界面，并接入系统相机、文件选择和应用更新。[Swift 菜单栏应用](src/mobile/macos/)管理基于 Tokio 和 Axum 的 [Rust 桥接服务](src/mobile/bridge-rs/)。桥接服务通过 HTTPS 向手机推送会话事件，通过本机 Unix 套接字连接 Codex 共享服务。

## 开发验证

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

测试覆盖默认路由、模型参数、工作目录、配置更新、插件同步、CLI 错误、超时和取消。上述测试在本机运行，无需向模型发起请求。

运行诊断保存在 `~/.local/state/righty/workers/<run_id>/`，设置 `XDG_STATE_HOME` 时使用该目录下的 `righty/workers/`。运行 `righty status` 查看最近更新的 20 次运行，或用 `righty status <run_id>` 查看指定运行。状态文件记录耗时、最后活动时间、事件数、工具步骤及 agy 会话 ID。Antigravity 的独立日志为同目录的 `agy.log`。调用结果携带 `progress_path`、agy 的 `log_path`，超时时包含 `timeout_kind`（`total` 或 `idle`），小队检查点也保留诊断链接。状态快照省略响应增量和工具参数，CLI 自身的日志可能包含任务细节。这些本地文件保留到手动清理。升级后重新连接插件以加载新版运行器。
