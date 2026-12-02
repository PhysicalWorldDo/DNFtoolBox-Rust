# Windows x64 本地发行验收

## 0.4.7 CNB 下载源

2026-12-02，新增自动、CNB、GitHub 下载源设置。101 项 Rust 测试、64 项前端测试通过；包含旧设置兼容、源切换时的过期刷新、无效镜像清单回退、安装包 SHA-256 失败回退和未检查更新时的发布页选择。`scripts/package.ps1 -Test` 完成 Windows x64 Release 构建与 PE 依赖检查。

Codex 内置浏览器验证了三种下载源保存、重新载入后的持久化、恢复默认值和 CNB 模式下空 GitHub 代理列表的保存。桌面与 640 像素视口无横向溢出，浏览器控制台没有 error/warn。请求记录确认保存的是 `settings.update.patch.downloadSource`。

实际发行 EXE 在 E 盘隔离工作区设置为 `downloadSource: "cnb"`，关闭 GitHub 代理后成功刷新出 23 个工具，目录状态 `fresh`、错误为空；本体更新检查匿名读到 CNB 的 v0.4.6、包大小 6,280,509 字节及正确 CNB 发布页。此时本地 v0.4.7 比已发布版本更新，因此不提供降级安装。

同一隔离工作区通过实际发行 EXE 安装 `dnf_avatar_workbench` 0.4.0，下载源限定 CNB。1,844,403 字节安装包通过 SHA-256 校验并完成安装，任务 `succeeded`、安装版本 0.4.0、错误为空。验收没有启动该工具。

ZIP 根目录唯一的 EXE 与单独交付的 EXE 校验一致。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,526,912 | `9113a8ddb51e6bced12a9f12493e0112b9772065d3a6099913f20743d3afff6a` |
| `dist/PhysicalWorldToolbox-0.4.7-win-x64.zip` | 6,329,000 | `b1fb6f052b994f61c7751bb83c73a55efb8f42bac89cf1a1a6c6c17e14ea5000` |

## 0.4.1 化裁间从 2.0.4 更新到 2.2.0

2026-11-22，构建源码 `7be8958`。使用[化裁间正式发行包](https://github.com/PhysicalWorldDo/DNF-Avatar-Studio/releases/tag/v2.2.0)和[发布时的 Registry 清单](https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/2929c7ed5aeb31dfe8130d3a14b19287d7cd32c1/tools/dnf_avatar_studio.json)。2.2.0 ZIP 为 6,727,442 字节，SHA-256 为 `28505318f0844dde6f33ca7dcdae0828d34335162f682264512863e0a4882627`。包内通过顶层 `version` 标明版本，入口为 `bin/run.cmd`。

隔离工作区先还原 2.0.4 和旧安装记录。0.4.0 报出附件中的清单不一致错误，原工具文件和安装记录与操作前逐字节相同。关闭测试下载源，在同一工作区用 0.4.1 重试，成功复用缓存并升级至 2.2.0。安装后的四个发行文件均与 ZIP 内容校验一致，测试用配置和数据、原安装时间、安装记录中的额外字段均得到保留。可在 `.work/update-incident-qa/` 查看新旧 EXE 的对照记录。

发行 EXE 的 12 个安装场景通过。工具 ID、入口、版本、渠道或哈希错误时，安装器拒绝替换，旧版文件和安装记录保持完整。使用成功升级后的真实后端快照，在 Codex 内置浏览器中确认工具库显示化裁间 v2.2.0「已安装」，关于页显示工具箱 v0.4.1。界面记录位于 `.work/update-publish-evidence/`。

65 项 Rust 测试和 46 项前端测试通过。便携 ZIP 根目录只有一个 EXE，解压后与下列单独的 EXE 校验一致。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,314,944 | `2d58504dcd1828fff7f2ea63f6b688baaf8caf0ca18f4ab1c7ef08c3acda3cd7` |
| `dist/PhysicalWorldToolbox-0.4.1-win-x64.zip` | 6,242,960 | `faa26bcd8e7b8bb95af9d50dcf4f8824d9821ebc03bd4df9f52be440ad97184b` |

## 0.4.0 首页固定卡片的单击和双击

2026-11-21，构建源码 `7a8dfce`。46 项前端测试通过。独立验收使用 Codex 内置浏览器，在 960 × 640 的首页滚动到第 2、3 行后，分别点击完全可见的固定卡。旧版单击会从 352 像素回到页顶，新版切换当前工具后滚动位置仍为 352 像素，焦点仍在点击的卡片上。

对 REP 播放器卡片执行一次原生双击，测试桥录得一次 `preferences.selectTool` 和一次带 `toolId: "rep_player"` 的 `tool.launch`。将这条原始启动请求交给最终 EXE，在隔离工作区中成功启动登记的测试入口，取得一条执行标记。未安装、忙碌及入口缺失的固定工具均未触发启动或安装。工具库中双击已安装或未安装工具的列表行仍只打开详情。界面证据在 `.work/home-double-qa/`，发行版的原生验证在 `.work/home-double-release/`。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,297,024 | `949f098a648a3e060b1df5be4ed79cda48d57e17f073411cf647f74c88b62430` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 6,238,173 | `44b0fe7fc23130d3c4067c162c46ae21ffe94655b048001dd6eafeed8a374f80` |

## 0.4.0 关于页 QQ 频道按钮

2026-11-21，构建源码 `6e2cc5f`。关于页将「QQ频道」作为第四个按钮放在「作者 B 站」右侧，与「问题反馈」共用按钮样式。独立图形界面验收使用内置浏览器与受控外链桥。390 像素宽时两按钮仍在同一行。35 项前端测试通过；最终 EXE 在隔离目录返回的频道地址为 `https://pd.qq.com/s/g907v9hdc`。界面证据位于 `.work/qq-button-qa/`。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,297,024 | `67828fdd8e2088ed76866c58b8a373fca69117a98393fb82e1156acf86309554` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 6,237,605 | `cf7ef88e131beb801cca439c5b1dffbb197bc6c8556fb5ae3f5c993a193beffd` |

## 0.4.0 关于页 QQ 频道邀请

2026-11-21，构建源码 `cdf078d`。关于页直接展示邀请文案与链接。内置浏览器在 1280 × 720 和 390 × 844 下验证了完整文案和换行；鼠标点击、键盘回车各产生一次 `system.openLink` 请求，目标均为 `qq-channel`，页面停留在关于页。受控测试桥记录请求，Rust 测试核对该目标解析为 `https://pd.qq.com/s/g907v9hdc`。35 项前端测试和 36 项 Rust 核心测试通过。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,297,024 | `0dc2d25bee7293313de95c9a391212fe5a3a70c1b3eb516b4d0a5248a6cecac1` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 6,237,602 | `f77f3c77e253518ac13082e6fa62c371c07e56e754bd921022bf402a972fcae4` |

ZIP 中唯一的 EXE 与单独交付的 EXE 校验一致。界面与宿主诊断记录保存在 `.work/qq-contact-qa/`。

## 0.4.0 化裁间激光裁床封面

2026-11-21，构建源码 `7f6f736`。化裁间首页大图和固定卡片共用 1915 × 821 的 WebP，画面为激光切割头、蜂窝裁床与平铺面料。32 项前端测试通过，随包资源经 Windows x64 Release 构建嵌入。已核对便携 ZIP 中唯一的 EXE 与单独交付的文件逐字节一致。[化裁间首页](home-tailoring-desktop.jpg) · [其他工具首页上的化裁间缩略图](home-skill-desktop.jpg)

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,296,512 | `9e6759eed59a4a3ec02105e256b9aedffd8b63f58b6b5a2ddbd5a2be11c0f132` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 6,237,724 | `fad08277cc2afe1e66e00c72fb9415350da2556e891142d8039067041bd87a75` |

独立验收在内置浏览器以 1420 × 900、640 × 440 和 390 × 844 三种视口核对裁床、固定卡片及标题的可见性。最终 EXE 的隔离副本在 538 毫秒内完成 WebView2 首屏就绪握手。原始验收记录位于 `.work/flatbed-qa/`。

## 0.4.0 首页固定工具与配图构建

2026-11-21，源码提交 `c412c67`。使用 `scripts/package.ps1` 构建 Windows x64 便携版，ZIP 根目录唯一的 EXE 与单独交付的 EXE 校验一致。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 15,165,440 | `df7f529b1fa74a4629081a69f42849adbc42f8862eb92be1ef4ce47640c16579` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 6,105,223 | `c18d510d82b41ded0904bffc26e9168faa6c0e4a74fd84637c3f55d96c5237b7` |

53 项 Rust 测试、32 项前端测试通过。使用含 23 个工具的真实目录缓存副本，分别启动十次正式 EXE 读写同一隔离工作区。旧配置中上次选中阿拉德调色，实际固定的是化裁间、技能染色工坊和 REP 播放器。新宿主返回化裁间作为首页选中项。重复固定化裁间保留原顺序；取消当前选中的技能染色工坊后回到化裁间；取消全部固定项再重启，名单仍为空。原生请求与回包保存在 `.work/pin-release/fcf8c32943114d40932a4823d1221173/`。

在 Codex 内置浏览器使用目录缓存和测试桥核验生产前端。工具库中，已固定项显示黄色实心图钉，未固定项显示轮廓图钉。首页轮播、卡片与版本动态随同一固定名单更新。640 × 440 下固定全部 23 款工具，前后切换能遍历每一项，启动按钮保持可点击。[工具库图钉对比](library-pin-comparison.jpg)

在 1420、640 和 390 像素宽的视口验证了该构建的主视觉与固定卡片。浏览器实际载入 1919 × 820 的化裁间图片。技能染色工坊使用独立的彩色能量环图片。独立子代理另从隔离副本启动该版本的 EXE，507 毫秒收到对应进程的 WebView2 就绪回执。

## 0.4.0 内嵌标题栏构建

2026-11-21，源码提交 `3b59e79`。以下文件由 `scripts/package.ps1` 生成。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 14,705,664 | `0b0f1172c941770f336a57e210073984a33555387b73026b80cb641d22353c84` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 5,647,525 | `bf2f89a7eaed242f4f052f312ba946ad4236f7d11c89873577d539d60e44d6d7` |

ZIP 内唯一的条目是根目录的 `PhysicalWorldToolbox.exe`，其解压内容的 SHA-256 与独立 EXE 一致。45 项 Rust 测试、21 项前端测试及 PE 导入检查通过。

正式 EXE 的隔离副本在 120 DPI 下用 451 毫秒完成 WebView2 首屏就绪握手。Win32 读数显示客户区与窗口顶边的距离为 0，四边、四角的缩放命中均正确。宿主响应最大化、还原、最小化和 Alt+F4，正常退出码为 0。最大化客户区与本机显示器工作区相同。原生宿主记录位于 `.work/embedded-window/native-a3642681d6314da7ac60c0b7fb2e917c/evidence.json`。

独立验收在 Codex 内置浏览器中加载生产前端，并以测试桥提供工具数据和窗口事件。1420 × 900、640 × 440、390 × 844 三种视口下，主视觉均延伸至顶边，搜索按钮和三个窗口按钮各自独立命中。640 × 440 首页下滚后标题栏使用实色背景，回顶恢复透明渐变。单击搜索或按 Ctrl+K 可聚焦搜索框；切换窗口焦点及最大化状态时，已输入的文本与光标位置保留。可取消任务的关闭请求先显示确认，提交或恢复文件时只显示等待与查看任务。[桌面界面截图](titlebar-home.jpg)

拖动与双击根据已锁定 Tauri 版本的命中规则核对标题区、搜索、窗口按钮和首页主操作。独立测试另起最终 EXE，读取 Win32 与 DWM 窗口边界，并记录了 486 毫秒的就绪握手。原生生命周期由上一段的宿主测试执行。独立复核记录位于 `.work/titlebar-qa/report.json`。

## 0.4.0 初版构建记录

2026-11-21，版本 0.4.0。验收对象为源码提交 `e6d56a6` 经 `scripts/package.ps1` 生成的发行物。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `dist/PhysicalWorldToolbox.exe` | 14,742,016 | `0c842505dc2fac617c81ed87daac7b7e125b7258d867f2dd67b118e1312ef072` |
| `dist/PhysicalWorldToolbox-0.4.0-win-x64.zip` | 5,666,334 | `28b28e37af2f4766b2f5e77cf764852e60fe00e552f0f7dbc424612cd5a4fe01` |

ZIP 根目录只有一个 EXE。解压数据流的 SHA-256 与单独交付的 EXE 一致。

| 验收场景 | 结果 |
| --- | --- |
| 构建与自动化 | Windows MSVC Release 构建通过。42 项 Rust 测试和 14 项前端测试通过。PE 导入检查通过。 |
| 真实窗口 | 仅复制最终 EXE 到空目录并启动。系统 WebView2 加载内嵌前端，在本机用约 0.6 秒返回首屏就绪回执，进程和会话标识匹配。 |
| 首次获取工具 | 最终 EXE 使用默认公开 Registry 获取 23 款工具。没有下载实际工具包。重新启动后从本地缓存读回 23 款。 |
| 旧工作区迁移 | 执行旧 0.3.0 发布 EXE 内嵌更新器生成的原版脚本，用最终 ZIP 在隔离副本中替换并启动 Rust 版。复核 53 个配置与工具文件的内容，旧目录中 22 款工具与 14 条安装记录可读。 |
| 工具安装与启动 | 在受控 HTTP Registry 和 ZIP 上验证下载、哈希校验、安装、真实 CMD 启动标记、升级、保留用户配置和数据、卸载。失败包未写入安装记录。 |
| 更新器与恢复 | 实际 helper 进程分别接收健康候选、无效镜像及版本不匹配候选。健康候选完成就绪握手，其余两种恢复原 EXE 的哈希并重新启动。升级进行时，写入请求返回忙状态。 |
| 事务与界面 | 故障注入覆盖部分复制、中断、外部修改保护、重复恢复及批量失败后重试。Codex 内置浏览器验证生产界面和事件契约。浏览器夹具模拟宿主，文件与进程行为由上述真实 EXE 测试覆盖。 |

系统 WebView2 已安装。缺失 Runtime 的提示分支未在干净虚拟机复验。断电场景使用故障注入和中断状态回放。旧版迁移从原更新器入口开始，旧版界面的点击流程未纳入测试。

## 复跑自动化测试

在 Windows x64 的 Visual Studio Developer PowerShell 中，从仓库根目录运行：

```powershell
cargo test --workspace --locked --target x86_64-pc-windows-msvc --features custom-protocol
node --test tests/*.test.mjs
```

本次本机的独立黑盒测试记录位于 `.work/qa/`，旧更新器迁移证据位于 `.work/legacy-upgrade/`。界面夹具的使用说明见 [前端验收](FRONTEND-VALIDATION.md)。
