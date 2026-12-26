# 附属应用：青影

Windows 附属应用是独立的当前用户安装包，不参与模块加载、自动启动或工具箱卸载。工具箱首页检测固定位置的播放器；「附属应用」通过 Windows 当前用户卸载项、安装目录及程序文件共同判定状态。卸载保留播放器 WebView 用户数据和已下载的安装包。不会删除本地媒体、Steam 订阅、工具箱设置或其他模块。

## 本地构建与远程分发

1. 同步更新 QingToolbox.Tauri/player 的 Cargo.toml、Cargo.lock、tauri.conf.json 和偏好设置版本文案。运行该目录的 build.ps1，先检查依赖的固定 SHA-256，然后构建独立的 Inno Setup 安装包。最终分发目录是 artifacts/qing-player/distribution。
2. 工具箱构建时只带 QingToolbox.Tauri/src-tauri/src/player-release.json 作为初始版本清单，不含播放器。首次发布前将构建生成的 latest.json 同步到这个文件；之后不需要为了更新播放器重新发布工具箱。缓存路径为 %LOCALAPPDATA%\QingToolbox\Apps\Cache\qing.player。缓存仅用于加速，每次安装都重新校验。
3. 经明确授权并完成许可核查后，将 distribution 下的 apps 目录合并到独立的 apps 分支根目录。先上传新版本安装包，再切换清单，保留先前版本文件。不要覆盖相同版本号的安装包。构建脚本不推送、不创建 Release。
4. 客户端点击「检查更新」时只访问该分支 apps/qing.player/latest.json。清单包含 id、version、size、sha256，固定应用 ID 是 qing.player，文件名为 QingPlayer-<version>-win-x64-setup.exe。只接受三段正式版本号、指定来源、最大 100 MiB、无跳转。清单的信任来源是官方仓库 HTTPS，摘要用于完整性验证，不是独立发行签名。
5. 用户确认后执行安装或更新；不自动修改 Windows 默认打开方式。未发布前没有缓存的电脑无法在线下载。安装后的应用可独立启动，偏好设置中的主题及字体跟随按需读取工具箱设置，工具箱无需常驻。
